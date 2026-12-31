# Server hardening, backups and restore

Phase 1 has no server of its own (Workers, D1, R2, Modal). This applies to any box run later (a VPS, the self-hosted
gateway, a render node, the Mac mini if it ever takes public traffic), and to the backups of D1 and R2 now.

## A new box: checklist (Debian/Ubuntu)

1. **Keys only.** Add your SSH key, then in `/etc/ssh/sshd_config.d/10-hardening.conf`:
   `PermitRootLogin no`, `PasswordAuthentication no`, `KbdInteractiveAuthentication no`, `AllowUsers deploy`,
   `X11Forwarding no`, `MaxAuthTries 3`. Test a second session before closing the first.
2. **No root.** A `deploy` user with `sudo`; every service runs as its own user with no shell and no sudo.
3. **Firewall, default deny:** `ufw default deny incoming; ufw allow 80,443/tcp; ufw enable`. SSH only over a private
   network (Tailscale or WireGuard), not open to the internet. Better still: no open ports at all behind a Cloudflare
   Tunnel. Set the provider's firewall too (Docker's published ports bypass `ufw`: bind them to `127.0.0.1`).
4. **Block the metadata address and private ranges** from worker users (`169.254.169.254`, `10/8`, `172.16/12`,
   `192.168/16`, `100.64/10`): a fetch that slips past the link check then reaches nothing.
5. **Updates by themselves:** `unattended-upgrades` with security updates and automatic reboot at a quiet hour; rebuild
   container images weekly so ffmpeg and yt-dlp stay current.
6. **Services sandboxed** (systemd): `NoNewPrivileges=yes`, `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`,
   `ReadWritePaths=<data>`, `MemoryMax=`, `CPUQuota=`, `TasksMax=`. Containers: non-root, `read_only`, `cap_drop: [ALL]`,
   `no-new-privileges`, never mount the Docker socket.
7. **TLS** by Caddy; HSTS; `/internal/*` answers 404 from outside (the current `Caddyfile.example` does this).
8. **Secrets** in a root-only file (`0600`) loaded by systemd, not in the compose file or the image. Disk encryption where
   the provider offers it.
9. **Watching:** `fail2ban` if SSH is reachable; alerts for disk over 80%, service down, odd traffic; logs off the box.
10. **Check monthly:** `ss -tlnp` (only expected ports), `last`, users and `authorized_keys`, pending reboots.

## Backups and restore

### D1 (accounts, jobs, ledger)

- **Time Travel** restores to any minute of the last 30 days (Workers Paid; 7 on Free). Nothing to set up. It restores
  **in place** (destructive, cannot make a copy), cancels running queries, and can itself be undone with the bookmark it
  returns.
  - Before every migration: `wrangler d1 time-travel info <db>` and write the bookmark in the deploy log.
  - Restore: `ADMISSION_PAUSED=1`, `wrangler d1 time-travel restore <db> --timestamp=<unix>`, then re-apply the deletions
    (below), check the ledger totals, unpause.
- **Nightly export**, kept outside D1: `wrangler d1 export <db> --remote --output=d1-<date>.sql` from a scheduled job (or a
  Cloudflare Workflow) into a **separate** R2 bucket `clipkit-backups` with its own write-only key, under a bucket lock of
  30 days (so a stolen app key cannot delete them), expired by a lifecycle rule after 90 days. Encrypt before upload
  (`age`), the private key kept offline: the export holds emails and password hashes. Note that an export blocks other
  queries while it runs; do it at a quiet hour.
- **Deletions survive a restore:** every account deletion also appends the user id and time to
  `clipkit-backups/deletions/`; after any restore, delete those again.

### R2 (uploads, clips)

- R2 has **no object versioning**: a deleted or overwritten object is gone.
- Uploads and clips are short-lived copies (the person keeps the original), so Phase 1 does not back them up: say so in the
  terms, with the retention times (7 days sources, 30 days outputs).
- Protect against our own mistakes: the app's key is limited to the one bucket; no code deletes by a prefix shorter than
  `u/<userId>/`; lifecycle rules only on `u/`, `cache/`, `j/` paths, reviewed like code.
- If something must be kept (later: brand kits, saved styles), copy it to `clipkit-backups` or lock that prefix.

### Code and configuration

Git (GitHub plus one local clone). `wrangler.toml`, migrations and the Modal app are in git; the list of secret **names**
and where each is set is in the deploy doc; values only in the stores and the founder's password manager.

### Restore drill

Once before launch and every 6 months, on a preview database: restore with Time Travel, load last night's export into a
fresh D1, time both, write down what was missing. A backup not restored is not a backup.

## Sources (read 2026-12-31)

- D1 Time Travel: https://developers.cloudflare.com/d1/reference/time-travel/
- R2 bucket locks: https://developers.cloudflare.com/r2/buckets/bucket-locks/ ; S3 API (versioning unimplemented):
  https://developers.cloudflare.com/r2/api/s3/api/
