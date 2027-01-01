// One clip to one account. What each platform asks of this screen is in docs/integrations/: TikTok wants the account's name, no
// privacy chosen beforehand, interaction boxes that start empty and the consent line; YouTube the channel, the privacy and "made for
// kids" chosen by the person.

import { useEffect, useId, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import type { Clip } from "../../bridge/cloudApi";
import type { Problem } from "../../bridge/types";
import { toProblem } from "../../lib/problem";
import { Button, Spinner } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { Field, FormError, formProblem, useSubmit } from "../form";
import { paths } from "../paths";
import { useServices } from "../services";
import { PLATFORM_NAMES, type AccountOptions, type SocialAccount } from "./api";

const PRIVACY: Record<string, string> = {
  public: "Public",
  unlisted: "Unlisted",
  private: "Private",
  PUBLIC_TO_EVERYONE: "Everyone",
  MUTUAL_FOLLOW_FRIENDS: "Friends",
  FOLLOWER_OF_CREATOR: "Followers",
  SELF_ONLY: "Only me",
};

const ACTION = { youtube: "Upload to YouTube", tiktok: "Post to TikTok", facebook: "Post to Facebook" };

function Check({ label, checked, onChange, disabled }: { label: ReactNode; checked: boolean; onChange: (on: boolean) => void; disabled?: boolean }) {
  return (
    <label className="post-check">
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
      <span>{label}</span>
    </label>
  );
}

function Text({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  const id = useId();
  return (
    <div className="labelled">
      <span>
        <label htmlFor={id}>{label}</label>
      </span>
      <textarea id={id} className="field" rows={3} value={value} onChange={(event) => onChange(event.target.value)} />
    </div>
  );
}

function Select({ label, value, onChange, children }: { label: string; value: string; onChange: (value: string) => void; children: ReactNode }) {
  const id = useId();
  return (
    <div className="labelled">
      <span>
        <label htmlFor={id}>{label}</label>
      </span>
      <select id={id} className="field" value={value} onChange={(event) => onChange(event.target.value)}>
        {children}
      </select>
    </div>
  );
}

export function PostDialog({ jobId, clip, aiMade, accounts, onClose, onPosted }: { jobId: string; clip: Clip; /** A video AI made: it is said to be. */ aiMade: boolean; accounts: SocialAccount[]; onClose: () => void; onPosted: () => void }) {
  const { posting } = useServices();
  const usable = accounts.filter((account) => !account.reconnect);
  const [accountId, setAccountId] = useState(usable.length === 1 ? usable[0].id : "");
  const account = usable.find((one) => one.id === accountId);
  const platform = account?.platform;

  const [options, setOptions] = useState<AccountOptions | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [privacy, setPrivacy] = useState("");
  useEffect(() => {
    setOptions(null);
    setProblem(null);
    setPrivacy("");
    if (!accountId) return;
    let current = true;
    posting!.options(accountId).then(
      (found) => current && setOptions(found),
      (thrown) => current && setProblem(toProblem(thrown)),
    );
    return () => void (current = false);
  }, [accountId, posting]);

  const [title, setTitle] = useState(clip.title);
  const [text, setText] = useState("");
  const [hashtags, setHashtags] = useState("");
  const [kids, setKids] = useState("");
  const [comment, setComment] = useState(false);
  const [duet, setDuet] = useState(false);
  const [stitch, setStitch] = useState(false);
  const [commercial, setCommercial] = useState(false);
  const [yourBrand, setYourBrand] = useState(false);
  const [branded, setBranded] = useState(false);
  const [cover, setCover] = useState(true);
  const [coverSecond, setCoverSecond] = useState("0");
  const [ai, setAi] = useState(aiMade);
  const [later, setLater] = useState(false);
  const [at, setAt] = useState("");

  const tiktok = platform === "tiktok";
  const youtube = platform === "youtube";
  const tooLong = !!options?.maxSeconds && clip.seconds > options.maxSeconds;
  const ready =
    !!options &&
    !tooLong &&
    (platform === "facebook" || !!privacy) &&
    (!youtube || (!!title.trim() && !!kids)) &&
    // What only TikTok asks stops only a TikTok post, whatever was ticked before another account was picked.
    (!tiktok || !commercial || yourBrand || branded) &&
    !(tiktok && branded && privacy === "SELF_ONLY") &&
    (!later || !!at);

  // What has to be chosen by the person before the button works, said so that a grey button is not a riddle.
  const choose = options && platform !== "facebook" ? [!privacy && "“Who can see it”", youtube && !kids && "“Is it made for kids?”"].filter(Boolean) : [];

  const send = useSubmit(async () => {
    const when = later ? new Date(at) : null;
    if (when && Number.isNaN(when.getTime())) throw formProblem("Choose a date and a time.");
    await posting!.create({
      jobId,
      clip: clip.n,
      accountId,
      title: tiktok ? "" : title,
      text,
      hashtags,
      privacy: platform === "facebook" ? "public" : privacy,
      ...(when ? { at: when.toISOString() } : {}),
      ai,
      ...(youtube ? { madeForKids: kids === "yes" } : {}),
      ...(tiktok ? { comment, duet, stitch, yourBrand: commercial && yourBrand, branded: commercial && branded, coverSecond: Number(coverSecond) || 0 } : { cover: cover && !!options?.cover }),
    });
    onPosted();
  });

  return (
    <Dialog title="Post this clip" onClose={onClose} wide>
      {usable.length === 0 ? (
        <>
          <p>
            Connect an account first, on your <Link to={paths.account}>Account page</Link>.
          </p>
          <div className="dialog-actions">
            <Button onClick={onClose}>Close</Button>
          </div>
        </>
      ) : (
        <form className="stack" onSubmit={send.submit} noValidate>
          <Select label="Account" value={accountId} onChange={setAccountId}>
            <option value="" disabled>
              Choose an account
            </option>
            {usable.map((one) => (
              <option key={one.id} value={one.id}>
                {PLATFORM_NAMES[one.platform]}: {one.name}
              </option>
            ))}
          </Select>
          <FormError problem={problem} />
          {accountId && !options && !problem ? <Spinner /> : null}
          {options && platform ? (
            <>
              {tiktok && options.nickname ? <p className="muted small">Posting as {options.nickname}.</p> : null}
              <video className="post-preview" src={clip.previewUrl} poster={clip.thumbnailUrl ?? undefined} controls playsInline preload="metadata" aria-label="The clip to be posted" />
              {tooLong ? <p className="notice error">This account can post at most {options.maxSeconds} seconds.</p> : null}
              {!tiktok ? <Field label="Title" value={title} maxLength={100} onChange={(event) => setTitle(event.target.value)} /> : null}
              <Text label={youtube ? "Description" : "Caption"} value={text} onChange={setText} />
              <Field label="Hashtags" help="Separated by spaces. They are added under the text." value={hashtags} onChange={(event) => setHashtags(event.target.value)} />
              {platform === "facebook" ? (
                <p className="muted small">Reels on a Facebook Page are public.</p>
              ) : (
                <Select label="Who can see it" value={privacy} onChange={setPrivacy}>
                  <option value="" disabled>
                    Choose
                  </option>
                  {options.privacy.map((value) => (
                    <option key={value} value={value} disabled={branded && value === "SELF_ONLY"}>
                      {PRIVACY[value] ?? value}
                    </option>
                  ))}
                </Select>
              )}
              {youtube ? (
                <Select label="Is it made for kids?" value={kids} onChange={setKids}>
                  <option value="" disabled>
                    Choose
                  </option>
                  <option value="no">No, it is not made for kids</option>
                  <option value="yes">Yes, it is made for kids</option>
                </Select>
              ) : null}
              {tiktok ? (
                <>
                  <fieldset className="post-group">
                    <legend>Let people</legend>
                    <Check label="Comment" checked={comment && !options.commentOff} disabled={options.commentOff} onChange={setComment} />
                    <Check label="Duet" checked={duet && !options.duetOff} disabled={options.duetOff} onChange={setDuet} />
                    <Check label="Stitch" checked={stitch && !options.stitchOff} disabled={options.stitchOff} onChange={setStitch} />
                  </fieldset>
                  <Check label="This post promotes a brand, product or service" checked={commercial} onChange={(on) => (setCommercial(on), on || (setYourBrand(false), setBranded(false)))} />
                  {commercial ? (
                    <fieldset className="post-group">
                      <legend>Whose</legend>
                      <Check label="Your brand (your own business)" checked={yourBrand} onChange={setYourBrand} />
                      <Check label="Branded content (someone else's, paid partnership; cannot be private)" checked={branded} onChange={(on) => (setBranded(on), on && privacy === "SELF_ONLY" && setPrivacy(""))} />
                      {!yourBrand && !branded ? <p className="muted small">Choose one or both to go on.</p> : null}
                    </fieldset>
                  ) : null}
                  <Field label="Cover: second of the video" type="number" min={0} max={Math.floor(clip.seconds)} value={coverSecond} onChange={(event) => setCoverSecond(event.target.value)} />
                </>
              ) : options.cover ? (
                <Check label="Use the clip's cover picture" checked={cover} onChange={setCover} />
              ) : (
                <p className="muted small">Facebook chooses the cover picture.</p>
              )}
              <Check label="Made or changed with AI" checked={ai} disabled={aiMade} onChange={setAi} />
              <Select label="When" value={later ? "later" : "now"} onChange={(value) => setLater(value === "later")}>
                <option value="now">Now</option>
                <option value="later">At a time I choose</option>
              </Select>
              {later ? <Field label="Date and time" type="datetime-local" value={at} onChange={(event) => setAt(event.target.value)} /> : null}
              {tiktok ? (
                <p className="muted small">
                  By posting, you agree to TikTok's{" "}
                  {commercial && branded ? (
                    <>
                      <a href="https://www.tiktok.com/legal/page/global/bc-policy/en" target="_blank" rel="noreferrer">
                        Branded Content Policy
                      </a>{" "}
                      and{" "}
                    </>
                  ) : null}
                  <a href="https://www.tiktok.com/legal/page/global/music-usage-confirmation/en" target="_blank" rel="noreferrer">
                    Music Usage Confirmation
                  </a>
                  . It can take a few minutes to show on your profile.
                </p>
              ) : null}
              {youtube ? (
                <p className="muted small">
                  By uploading you agree to the{" "}
                  <a href="https://www.youtube.com/t/terms" target="_blank" rel="noreferrer">
                    YouTube Terms of Service
                  </a>
                  .
                </p>
              ) : null}
              <p className="muted small">Post only what you have the right to post.</p>
            </>
          ) : null}
          <FormError problem={send.problem} />
          {choose.length ? <p className="muted small">To go on, choose {choose.join(" and ")}.</p> : null}
          <div className="dialog-actions">
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" type="submit" busy={send.busy} disabled={!ready}>
              {platform ? ACTION[platform] : "Post"}
            </Button>
          </div>
        </form>
      )}
    </Dialog>
  );
}
