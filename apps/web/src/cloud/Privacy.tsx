import { Link } from "react-router-dom";
import { APP_NAME } from "../lib/steps";
import { Button } from "../ui";
import { useAnalyticsChoice } from "./AnalyticsBanner";
import { chooseAnalytics } from "./analytics";
import { COMPANY, Confirm, LegalPage, NewDraft } from "./Legal";
import { paths } from "./paths";

/** How long each thing is kept, as the code enforces it (apps/api/src/maintenance.ts unless said otherwise). */
const KEPT: [string, string][] = [
  ["Your account (email address, password hash)", "Until you delete it. An account whose email address was never confirmed is removed after 30 days."],
  ["Being signed in", "30 days at most, or until you sign out or reset your password."],
  ["Links we email you", "Confirmation links work for 24 hours, password links for 30 minutes; their records are removed within a day after that."],
  ["Your logo, brand colours and saved templates", "Until you remove them or delete your account. A logo upload that was not finished: 1 day."],
  ["B-roll: your own videos and stock footage you chose", "Until you remove it or delete your account. One that no clip shows: 30 days after it was added. An unfinished upload: 1 day."],
  ["Videos you upload", "7 days (longer only while clips are still being made from one). An unfinished upload: 1 day."],
  ["Clips, thumbnails, transcripts and other working files", "30 days after the job ends, then deleted. Download what you want to keep."],
  ["The list of your jobs (link or file name, title, status)", "Until you delete your account."],
  ["What you asked the AI to change in a clip", "30 days after that request ends, then deleted."],
  ["Videos made from an idea: what you typed, the script, the voice, the pictures and the video (draft — lawyer to check)", "30 days after the job ends, then deleted."],
  ["Connected YouTube, TikTok and Facebook accounts and their tokens (draft — lawyer to check)", "Until you disconnect the account or delete yours. One that no longer works: 14 days."],
  ["Posts to those accounts: title, text, settings and link (draft — lawyer to check)", "30 days after the post is done or has failed, then deleted. At once when you disconnect the account."],
  ["Sound, title, description, transcript and speaker data of a YouTube video, unlisted ones too (shared cache)", "30 days from when they were made."],
  ["Counters that limit repeated tries (hashes made from email or internet address)", "1 day."],
  ["Record of failed sign-ins", "1 year."],
  ["Credit history, job cost records and other security records", "Kept for our accounts and for security, also after deletion, without your email address."],
  ["Database backups", "30 days."],
  ["Server logs", "7 days."],
];

export function Privacy() {
  const analytics = useAnalyticsChoice();
  return (
    <LegalPage title="Privacy Policy">
      <p>
        {APP_NAME} is a service that makes short clips from long videos. It is run by {COMPANY.name}, {COMPANY.address} ("we"), which decides how your personal data is used.
        Contact: {COMPANY.email}. <Confirm>whether an EU or UK representative or a data protection officer has to be named</Confirm>
      </p>

      <h2>What we collect</h2>
      <ul>
        <li>
          <strong>Account:</strong> your email address, your password (stored only as a salted hash, never as you typed it), the invite code you used, and when the account was made
          and confirmed.
        </li>
        <li>
          <strong>What you give us to work on:</strong> the videos you upload (with their file name, size and length) or the YouTube links you paste, the changes you make to
          clips in the editor, and what you type when you ask the AI for a change. If you set them up, also your logo, brand colours, font choice and saved templates.
        </li>
        <li>
          <strong>Videos made from an idea</strong> (if you use this): the idea you type and the script as you approve it. <NewDraft />
        </li>
        <li>
          <strong>Posting</strong> (only if you connect an account): see <a href="#connected-accounts">Connected accounts and posting</a>. <NewDraft />
        </li>
        <li>
          <strong>What we make from it:</strong> the sound, a transcript of what is said (which can include personal data of anyone who speaks or is spoken about), still pictures
          from the video, the clips, thumbnails and titles.
        </li>
        <li>
          <strong>Use of the service:</strong> your jobs and their status (and when you last had a job’s page open), your credit history (including a note our staff may write when giving or correcting credits), and security
          records of sign-ins, password resets and account actions.
        </li>
        <li>
          <strong>Technical data:</strong> your internet (IP) address reaches our hosting provider and the bot check. We use it to limit repeated tries, stored as a hash. Our own
          logs are made to record random identifiers, status, timings and costs: email addresses, IP addresses, video links and transcripts are left out or blanked.
        </li>
      </ul>

      <h2>Why we use it, and on what legal basis</h2>
      <ul>
        <li>To run your account and make your clips: needed to perform our contract with you.</li>
        <li>
          To email you when a video you asked for is ready, or could not be made: needed to perform our contract with you. You can switch these emails off on your Account page or
          with the link in each one.
        </li>
        <li>To keep the service secure and working, stop abuse, and find errors: our legitimate interests.</li>
        <li>To count how the website is used: only with your consent, which you can take back at any time.</li>
        <li>To keep records of money and credits: our legal obligations and legitimate interests.</li>
      </ul>
      <p>
        An email address and a password are needed to have an account; without them we cannot provide the service. We do not make decisions about you by automated means that have
        legal or similarly significant effects. We do not sell your personal information, do not share it for advertising, and do not use your videos to train AI models.
      </p>

      <h2>Who else handles it</h2>
      <p>These companies process data for us, each only for its part:</p>
      <ul>
        <li>
          <strong>Cloudflare:</strong> hosting, database, file storage, server logs, and the "are you a person" check (Turnstile) on the sign-up, sign-in and password forms.
        </li>
        <li>
          <strong>Modal:</strong> the computers that process your video. It keeps what a processing step is given and returns for up to 7 days, and its logs for up to 30 days.{" "}
          <Confirm>the Modal plan and region</Confirm> For a video made from an idea, the AI voice is also made there, by an open voice model we run ourselves: no separate voice
          company receives the script. The voice's sound then goes to Groq or Deepgram, to time the captions. <NewDraft />
        </li>
        <li>
          <strong>Groq:</strong> turns speech into text; receives the sound and, for a YouTube link, names taken from the video's page to help with spelling. We use its Zero Data
          Retention setting, so that it does not keep them.{" "}
          <Confirm>Zero Data Retention is switched on in the Groq account; without it Groq may log audio for up to 30 days</Confirm>
        </li>
        <li>
          <strong>Deepgram:</strong> turns speech into text for some languages; receives the same as Groq. Our requests opt out of its model improvement programme, so that it keeps
          the data only as long as needed to answer.
        </li>
        <li>
          <strong>OpenRouter, and the AI model providers it passes requests to</strong> (for example Anthropic models run by Amazon or Google): choose the moments and write titles;
          receive the transcript, some still pictures and, for a YouTube link, the video's title, channel name and chapter titles. The name of a file you upload is not sent to
          them. When you ask for a change to a clip in the editor, they receive what you typed and the words of that clip. With "Edit my video" they receive the words of the whole recording. For a video made from an idea they receive the idea and the script, to write it, check that it is allowed and
          describe its pictures. <NewDraft /> We ask for providers that keep nothing (zero data
          retention) and do not collect data for training.{" "}
          <Confirm>the OpenRouter account is set to "ZDR only" with logging off</Confirm>
        </li>
        <li>
          <strong>fal.ai</strong> (only for a video made from an idea): draws its pictures; receives a short description of each picture, made from your idea and script, and
          nothing about you. We ask it not to keep the request and to delete the picture within an hour. Its terms let it use anonymised usage data, which may be derived from what
          is sent, to improve its services and models. <NewDraft />{" "}
          <Confirm>whether videos from an idea are switched on, and fal.ai's terms and data processing agreement</Confirm>
        </li>
        <li>
          <strong>Pixabay and Pexels</strong> (only if you use b-roll): receive a few words to search for stock video, either what you type or words the AI picks from the clip,
          and nothing about you. Stock video we fetch is kept and may be offered to other people who search for it; what you upload yourself is never shared.{" "}
          <Confirm>whether b-roll is switched on, and which of the two services are used</Confirm>
        </li>
        <li>
          <strong>Dodo Payments</strong> (only if you buy credits): sells them to you as the merchant of record. It receives your email address and what you enter on its payment page, and keeps
          its own records under its own privacy policy. We receive the amounts and its reference numbers, never your card number, and keep them with our records of credits.{" "}
          <Confirm>whether credits are on sale, and the data processing terms with Dodo Payments</Confirm>
        </li>
        <li>
          <strong>Resend:</strong> sends our emails; receives your email address and the message, and keeps it for 30 days.
        </li>
        <li>
          <strong>PostHog</strong> (only if you allow analytics): receives a few named events, a random identifier for your browser, the random number of a video job where it
          applies, and your browser and IP details. No email address, link, file name or title. <Confirm>whether it is switched on, its region, its retention period and IP discarding</Confirm>
        </li>
        <li>
          <strong>Sentry:</strong> error reports from the website and server, with email addresses, links, tokens, file names and quoted text blanked out; the website's reports reach it from your
          IP address. It keeps them for 30 to 90 days. <Confirm>whether it is switched on, the plan, and IP storage off</Confirm>
        </li>
        <li>
          <strong>YouTube</strong>, when you paste a link: we fetch the video from it. <Confirm>the name of the network proxy service, if one is used to reach YouTube</Confirm>
        </li>
        <li>
          <strong>YouTube (Google), TikTok and Meta (Facebook)</strong>, only when you post to them: receive the video and what you chose to send with it, and handle it under their
          own privacy policies. <NewDraft />
        </li>
      </ul>
      <p>
        For a YouTube link, public or unlisted, we store what was fetched (the sound, title, description and other details of its page) and what was made from the sound (the
        transcript and who speaks when) for 30 days, and may reuse it when another person pastes the same link. That copy records nothing about who asked. Uploaded files are never
        shared: if a video should not be handled this way, upload it instead.
      </p>
      <p>
        Our staff can see your account, the list of your jobs (including video titles) and your credit history, and can, where needed to support you, stop abuse or run the service,
        open stored videos, transcripts and clips. We may also disclose data where the law requires it.
      </p>
      <p>
        Most of these companies are in the United States, so your data is processed outside the country you may live in.{" "}
        <Confirm>a data processing agreement with each, and the safeguard used for transfers from the EU and UK (standard contractual clauses or the Data Privacy Framework)</Confirm>
      </p>

      <h2 id="connected-accounts">Connected accounts and posting</h2>
      <p>
        <NewDraft /> <Confirm>whether posting is switched on, and for which platforms</Confirm>
      </p>
      <p>You can connect a YouTube channel, a TikTok account or a Facebook Page to post your clips there. Nothing is posted unless you ask for it, then or at a time you choose.</p>
      <ul>
        <li>
          <strong>What we read:</strong> the name and id of the channel, account or Page, and what it allows when posting (for TikTok, who can see a post and whether comments and
          the like are on). After posting, whether the video went up, and its link.
        </li>
        <li>
          <strong>What we keep:</strong> that name and id; the tokens that let us post, encrypted (we never see your password there); and for each post its title, text, settings,
          time, status and link. How long is in the table below. A note that an upload began (platform, channel or account id, your account and the time) is kept for a day, to hold
          the daily limit; disconnecting does not remove it.
        </li>
        <li>
          <strong>What we send:</strong> the video, and the title, description or caption, hashtags, cover picture and settings you chose, to the platform you post to.
        </li>
      </ul>
      <p>
        YouTube posting uses YouTube API Services. The{" "}
        <a href="https://policies.google.com/privacy" target="_blank" rel="noreferrer">
          Google Privacy Policy
        </a>{" "}
        applies to what Google receives, and you can also take our access away at{" "}
        <a href="https://myaccount.google.com/permissions" target="_blank" rel="noreferrer">
          myaccount.google.com/permissions
        </a>
        .
      </p>
      <p>
        <strong>To delete this data:</strong> press Disconnect on the Account page. The account, its tokens and its posts are deleted from our database at once (backups: up to 30
        days), and YouTube and TikTok are told to cancel our access. For Facebook, also remove {APP_NAME} under Business integrations in your Facebook settings. Deleting your{" "}
        {APP_NAME} account does the same for every connected account. Videos already posted stay on the platform: delete them there. You can also write to {COMPANY.email} to ask for
        deletion or with any question about this.
      </p>

      <h2>How long we keep it</h2>
      <div className="legal-table">
        <table>
          <thead>
            <tr>
              <th>What</th>
              <th>How long</th>
            </tr>
          </thead>
          <tbody>
            {KEPT.map(([what, time]) => (
              <tr key={what}>
                <td>{what}</td>
                <td>{time}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <h2>Deleting your account</h2>
      <p>
        You can delete your account on the Account page at any time. Your account, sessions, uploads, jobs, clips and any notes our staff wrote about your credits are removed from
        our database and file storage straight away, and the storage is swept again for a day. What stays: your credit history, job cost records and security records under a random account number without your email address; a
        keyed hash of your email address, so that welcome credits are given only once; database backups for up to 30 days; and copies held by the companies above for the periods
        given there. Unused credits are lost.
      </p>

      <h2>Your rights</h2>
      <p>
        Depending on where you live, you can ask to see your data, have it corrected or deleted, restrict or object to its use, receive it in a portable form, and take back consent.
        On the Account page, "Download my data" gives you a JSON file of your account data and the list of your files, and "Delete account" erases it. For anything else write to{" "}
        {COMPANY.email}. We answer within one month (the law allows longer for complex requests, and we will tell you). You may also complain to your data protection authority, for
        example the Information Commissioner's Office (ico.org.uk) in the UK.
      </p>
      <p>
        <strong>California:</strong> you may ask to know, correct or delete your personal information, and will not be treated worse for doing so. We do not sell or share it as
        those words are used in California law, and we do not use sensitive personal information beyond providing the service. We answer within 45 days. We treat a Global Privacy
        Control or Do Not Track signal from your browser as a refusal of analytics.
      </p>

      <h2 id="cookies">Cookies and browser storage</h2>
      <ul>
        <li>
          <strong>One cookie,</strong> <code>__Host-clipkit_session</code>, keeps you signed in for up to 30 days. It is strictly necessary and is not used for tracking.
        </li>
        <li>
          <strong>Browser storage</strong> remembers how far an upload has got (removed when you sign out or delete your account) and your answer about analytics.
        </li>
        <li>
          <strong>The bot check</strong> (Cloudflare Turnstile) may use storage of its own to tell people from programs.
        </li>
        <li>
          <strong>Analytics</strong> (PostHog) is off unless you allow it. Then it keeps a random identifier and notes of what was counted in browser storage, not in a cookie.
        </li>
      </ul>
      {analytics === "off" ? null : analytics === "blocked" ? (
        <p>
          Your browser sends a Global Privacy Control or Do Not Track signal, so analytics <strong>stays off</strong> here.
        </p>
      ) : (
        <p>
          Analytics is <strong>{analytics === "yes" ? "allowed" : "not allowed"}</strong> in this browser.{" "}
          <Button onClick={() => chooseAnalytics(analytics === "yes" ? "no" : "yes")}>{analytics === "yes" ? "Turn analytics off" : "Allow analytics"}</Button>
        </p>
      )}

      <h2>Children</h2>
      <p>{APP_NAME} is not for anyone under 18, and we do not knowingly collect their data.</p>

      <h2>Changes</h2>
      <p>
        If this policy changes we will update this page and its date, and tell you by email when the change matters. See also the <Link to={paths.terms}>Terms of Service</Link>.
      </p>
    </LegalPage>
  );
}
