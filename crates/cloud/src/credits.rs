//! Credits: what users pay for what the AI and the machine use. The gateway owns all the money; the workers only ask (hold before a job,
//! charge as it goes, release when it ends). 1 credit = 1 US cent of what the user is charged, and what the user is charged is what we
//! were charged times `margin`.
//!
//! The ledger (`credit_ledger`) is append-only and the balance is the sum of its `delta`. A job's row in `credit_holds` carries what is held
//! for it, what it has used at cost (US dollars) and how many credits that has been charged so far, so that fractions of a credit carry
//! within the job: the job is charged `ceil(used * margin * 100)` credits in all (at least 1 once it used anything), and each charge adds
//! only the difference.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::db::Db;

/// What the operator sets (`CLIPKIT_SIGNUP_CREDITS`, `CLIPKIT_CREDIT_MARGIN`, `CLIPKIT_DAILY_CREDIT_CAP`).
#[derive(Debug, Clone, PartialEq)]
pub struct CreditsConfig {
    /// Credits a new account starts with.
    pub signup: i64,
    /// What the user is charged per unit of what we are charged.
    pub margin: f64,
    /// Most credits one user may spend in 24 hours; none: no cap.
    pub daily_cap: Option<i64>,
}

impl Default for CreditsConfig {
    fn default() -> Self {
        Self { signup: 100, margin: 3.0, daily_cap: None }
    }
}

/// The kinds of use a worker may charge.
pub const CHARGE_KINDS: [&str; 4] = ["ai", "speech", "render", "storage"];

const DAY: i64 = 24 * 3600;

/// Why a hold or a charge says stop.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// `balance` is what the account has, `needed` what was asked for (or, for a charge, what the job has used so far).
    OutOfCredits { balance: i64, needed: i64 },
    DailyCap { spent: i64, cap: i64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Charged {
    pub balance: i64,
    /// Set when the worker must stop the job (the credits are charged all the same: the money was spent).
    pub stop: Option<Refusal>,
}

/// One line of the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i64,
    pub delta: i64,
    pub kind: String,
    pub job_id: Option<String>,
    pub detail: Value,
    pub created_at: i64,
}

impl Entry {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "delta": self.delta, "kind": self.kind, "job_id": self.job_id, "detail": self.detail, "created_at": self.created_at })
    }
}

fn balance(conn: &Connection, user: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1", params![user], |row| row.get(0))
}

/// What the user's jobs hold and have not yet used, leaving out `except`.
fn held_unused(conn: &Connection, user: i64, except: Option<&str>) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(SUM(MAX(amount - charged, 0)), 0) FROM credit_holds WHERE user_id = ?1 AND job_id != ?2",
        params![user, except.unwrap_or("")],
        |row| row.get(0),
    )
}

fn spent_since(conn: &Connection, user: i64, since: i64) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1 AND delta < 0 AND kind IN ('ai', 'speech', 'render', 'storage') AND created_at >= ?2",
        params![user, since],
        |row| row.get(0),
    )
}

fn add_row(conn: &Connection, user: i64, delta: i64, kind: &str, job: Option<&str>, detail: &Value, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO credit_ledger (user_id, delta, kind, job_id, detail_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![user, delta, kind, job, detail.to_string(), now],
    )?;
    Ok(())
}

impl Db {
    pub fn credit_balance(&self, user: i64) -> rusqlite::Result<i64> {
        balance(&self.conn(), user)
    }

    /// Credits held for jobs that are running and not yet used.
    pub fn credit_held(&self, user: i64) -> rusqlite::Result<i64> {
        held_unused(&self.conn(), user, None)
    }

    pub fn credit_spent_since(&self, user: i64, since: i64) -> rusqlite::Result<i64> {
        spent_since(&self.conn(), user, since)
    }

    /// Adds credits (a sign-up gift, an operator's grant, later a payment). Returns the new balance.
    pub fn credit_grant(&self, user: i64, credits: i64, kind: &str, note: Option<&str>, now: i64) -> rusqlite::Result<i64> {
        let conn = self.conn();
        add_row(&conn, user, credits, kind, None, &json!({ "note": note }), now)?;
        balance(&conn, user)
    }

    /// The last `limit` lines, newest first.
    pub fn credit_history(&self, user: i64, limit: usize) -> rusqlite::Result<Vec<Entry>> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT id, delta, kind, job_id, detail_json, created_at FROM credit_ledger WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2")?;
        let rows = statement.query_map(params![user, limit as i64], |row| {
            Ok(Entry {
                id: row.get(0)?,
                delta: row.get(1)?,
                kind: row.get(2)?,
                job_id: row.get(3)?,
                detail: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or(Value::Null),
                created_at: row.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// Sets aside `estimate` credits for a job. Refused when what the account can use (its balance less what its other jobs hold) is less, or
    /// when it would pass the daily cap. Asking again for the same job replaces its hold.
    pub fn credit_hold(&self, user: i64, job: &str, estimate: i64, cap: Option<i64>, now: i64) -> rusqlite::Result<Result<i64, Refusal>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let have = balance(&tx, user)?;
        if have - held_unused(&tx, user, Some(job))? < estimate {
            return Ok(Err(Refusal::OutOfCredits { balance: have, needed: estimate }));
        }
        if let Some(cap) = cap {
            let spent = spent_since(&tx, user, now - DAY)?;
            if spent + estimate > cap {
                return Ok(Err(Refusal::DailyCap { spent, cap }));
            }
        }
        tx.execute(
            "INSERT INTO credit_holds (user_id, job_id, amount, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(user_id, job_id) DO UPDATE SET amount = excluded.amount",
            params![user, job, estimate, now],
        )?;
        tx.commit()?;
        Ok(Ok(estimate))
    }

    /// Charges the job for what it used: `cost_usd` is what we were charged. The ledger is always debited (the money is spent); the answer says
    /// stop when the job has used more than it held and the account has nothing left, or when the account is past its daily cap.
    #[allow(clippy::too_many_arguments)]
    pub fn credit_charge(&self, user: i64, job: &str, kind: &str, cost_usd: f64, margin: f64, detail: &Value, cap: Option<i64>, now: i64) -> rusqlite::Result<Charged> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        tx.execute("INSERT OR IGNORE INTO credit_holds (user_id, job_id, amount, created_at) VALUES (?1, ?2, 0, ?3)", params![user, job, now])?;
        let (hold, used, charged): (i64, f64, i64) =
            tx.query_row("SELECT amount, used_usd, charged FROM credit_holds WHERE user_id = ?1 AND job_id = ?2", params![user, job], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let used = used + cost_usd;
        let target = if used > 0.0 { ((used * margin * 100.0) - 1e-9).ceil().max(1.0) as i64 } else { 0 };
        let delta = (target - charged).max(0);
        if delta > 0 {
            let mut detail = detail.clone();
            if let Value::Object(map) = &mut detail {
                map.insert("cost_usd".into(), json!(cost_usd));
            } else {
                detail = json!({ "cost_usd": cost_usd, "detail": detail });
            }
            add_row(&tx, user, -delta, kind, Some(job), &detail, now)?;
        }
        tx.execute("UPDATE credit_holds SET used_usd = ?3, charged = ?4 WHERE user_id = ?1 AND job_id = ?2", params![user, job, used, charged + delta])?;
        let have = balance(&tx, user)?;
        let mut stop = None;
        if charged + delta > hold && have - held_unused(&tx, user, Some(job))? < 0 {
            stop = Some(Refusal::OutOfCredits { balance: have, needed: charged + delta });
        } else if let Some(cap) = cap {
            let spent = spent_since(&tx, user, now - DAY)?;
            if spent > cap {
                stop = Some(Refusal::DailyCap { spent, cap });
            }
        }
        tx.commit()?;
        Ok(Charged { balance: have, stop })
    }

    /// The job ended: what it held and did not use is free again. True when it had a hold.
    pub fn credit_release(&self, user: i64, job: &str) -> rusqlite::Result<bool> {
        let changed = self.conn().execute("UPDATE credit_holds SET amount = 0 WHERE user_id = ?1 AND job_id = ?2 AND amount != 0", params![user, job])?;
        Ok(changed > 0)
    }

    /// Forgets the hold rows of jobs that ended long ago (their charges stay in the ledger).
    pub fn credit_prune(&self, before: i64) -> rusqlite::Result<usize> {
        self.conn().execute("DELETE FROM credit_holds WHERE amount = 0 AND created_at < ?1", params![before])
    }

    pub fn user_id_of_email(&self, email: &str) -> rusqlite::Result<Option<i64>> {
        self.conn().query_row("SELECT id FROM users WHERE email = ?1", params![email], |row| row.get(0)).optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with_user(grant: i64) -> (Db, i64) {
        let db = Db::in_memory().unwrap();
        let user = db.create_user("a@example.com", "hash", 1).unwrap().unwrap();
        if grant > 0 {
            db.credit_grant(user, grant, "signup", None, 1).unwrap();
        }
        (db, user)
    }

    #[test]
    fn a_grant_adds_and_the_history_is_newest_first() {
        let (db, user) = db_with_user(100);
        assert_eq!(db.credit_grant(user, 50, "grant", Some("thanks"), 2).unwrap(), 150);
        let history = db.credit_history(user, 10).unwrap();
        assert_eq!((history[0].delta, history[0].kind.as_str()), (50, "grant"));
        assert_eq!(history[0].detail["note"], "thanks");
        assert_eq!(history[1].kind, "signup");
    }

    #[test]
    fn a_hold_needs_the_balance_and_holds_count_against_other_jobs() {
        let (db, user) = db_with_user(100);
        assert_eq!(db.credit_hold(user, "1", 60, None, 10).unwrap(), Ok(60));
        assert_eq!(db.credit_held(user).unwrap(), 60);
        // 40 left to use: a second job holding 50 is refused, 40 is not.
        assert_eq!(db.credit_hold(user, "2", 50, None, 10).unwrap(), Err(Refusal::OutOfCredits { balance: 100, needed: 50 }));
        assert_eq!(db.credit_hold(user, "2", 40, None, 10).unwrap(), Ok(40));
        // The same job asking again replaces its hold instead of adding to it.
        assert_eq!(db.credit_hold(user, "1", 60, None, 10).unwrap(), Ok(60));
        assert_eq!(db.credit_held(user).unwrap(), 100);
        assert!(db.credit_release(user, "1").unwrap());
        assert!(!db.credit_release(user, "1").unwrap());
        assert_eq!(db.credit_held(user).unwrap(), 40);
        assert_eq!(db.credit_balance(user).unwrap(), 100, "a hold is not a charge");
    }

    #[test]
    fn charges_carry_fractions_within_a_job_and_round_up_in_all() {
        let (db, user) = db_with_user(100);
        db.credit_hold(user, "7", 20, None, 10).unwrap().unwrap();
        // $0.004 x 3 x 100 = 1.2 credits: rounded up to 2.
        let answer = db.credit_charge(user, "7", "ai", 0.004, 3.0, &json!({"model": "m"}), None, 11).unwrap();
        assert_eq!(answer, Charged { balance: 98, stop: None });
        // Another $0.004 makes 2.4 in all: 3 credits, so 1 more now.
        assert_eq!(db.credit_charge(user, "7", "ai", 0.004, 3.0, &json!({}), None, 12).unwrap().balance, 97);
        // $0.001 more: 2.7 in all, still 3: nothing new is written.
        let before = db.credit_history(user, 50).unwrap().len();
        assert_eq!(db.credit_charge(user, "7", "speech", 0.001, 3.0, &json!({}), None, 13).unwrap().balance, 97);
        assert_eq!(db.credit_history(user, 50).unwrap().len(), before);
        let rows = db.credit_history(user, 2).unwrap();
        assert_eq!((rows[1].delta, rows[0].delta, rows[0].job_id.as_deref(), rows[0].kind.as_str()), (-2, -1, Some("7"), "ai"));
        assert_eq!(rows[1].detail["cost_usd"], 0.004);
    }

    #[test]
    fn a_job_over_its_hold_with_nothing_left_is_told_to_stop_and_is_charged_all_the_same() {
        let (db, user) = db_with_user(10);
        db.credit_hold(user, "1", 5, None, 10).unwrap().unwrap();
        // Within the hold (5 credits): fine. $0.05 x 3 x 100 = 15 credits in all.
        assert_eq!(db.credit_charge(user, "1", "ai", 0.016, 3.0, &json!({}), None, 11).unwrap().stop, None);
        let over = db.credit_charge(user, "1", "ai", 0.05, 3.0, &json!({}), None, 12).unwrap();
        assert_eq!(over.balance, -10, "10 granted, 20 charged (0.066 x 300 = 19.8)");
        assert!(matches!(over.stop, Some(Refusal::OutOfCredits { .. })));
    }

    #[test]
    fn over_the_hold_is_fine_while_the_balance_covers_it() {
        let (db, user) = db_with_user(100);
        db.credit_hold(user, "1", 5, None, 10).unwrap().unwrap();
        assert_eq!(db.credit_charge(user, "1", "ai", 0.1, 3.0, &json!({}), None, 11).unwrap(), Charged { balance: 70, stop: None });
        // Another job's hold is not for this one to spend.
        db.credit_hold(user, "2", 65, None, 12).unwrap().unwrap();
        assert!(db.credit_charge(user, "1", "ai", 0.05, 3.0, &json!({}), None, 13).unwrap().stop.is_some());
    }

    #[test]
    fn a_zero_balance_cannot_hold_and_the_daily_cap_counts_what_was_spent() {
        let (db, user) = db_with_user(0);
        assert_eq!(db.credit_hold(user, "1", 1, None, 10).unwrap(), Err(Refusal::OutOfCredits { balance: 0, needed: 1 }));
        db.credit_grant(user, 1000, "grant", None, 1).unwrap();
        db.credit_charge(user, "x", "render", 0.1, 3.0, &json!({}), Some(50), 100).unwrap();
        assert_eq!(db.credit_spent_since(user, 0).unwrap(), 30);
        assert_eq!(db.credit_hold(user, "1", 21, Some(50), 200).unwrap(), Err(Refusal::DailyCap { spent: 30, cap: 50 }));
        assert_eq!(db.credit_hold(user, "1", 20, Some(50), 200).unwrap(), Ok(20));
        // A day later the cap is clear again.
        assert_eq!(db.credit_hold(user, "2", 50, Some(50), 100 + DAY + 1).unwrap(), Ok(50));
        // Past the cap while running: stop.
        assert!(matches!(db.credit_charge(user, "1", "ai", 0.2, 3.0, &json!({}), Some(50), 300).unwrap().stop, Some(Refusal::DailyCap { .. })));
        // A grant is not spending.
        assert_eq!(db.credit_spent_since(user, 0).unwrap(), 90);
    }
}
