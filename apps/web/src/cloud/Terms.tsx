import { Link } from "react-router-dom";
import { APP_NAME } from "../lib/steps";
import { COMPANY, Confirm, LegalPage, NewDraft } from "./Legal";
import { paths } from "./paths";

export function Terms() {
  return (
    <LegalPage title="Terms of Service">
      <p>
        These terms are an agreement between you and {COMPANY.name}, {COMPANY.address} ("we"), for using {APP_NAME}, a service that makes short clips from long videos. By making an
        account you agree to them. How we handle personal data is in the <Link to={paths.privacy}>Privacy Policy</Link>.
      </p>

      <h2>Your account</h2>
      <p>
        {APP_NAME} is invite-only for now. You must be at least 18. Give your own email address, keep your password to yourself, and tell us if someone else may have used your
        account. You are responsible for what is done with it. If you use {APP_NAME} for a company, you confirm that you may agree for it.
      </p>

      <h2>Your content, and the rights you need</h2>
      <p>You keep all rights you have in what you upload or link to, and in the clips made from it. We claim no ownership.</p>
      <p>
        <strong>Only give us a video if it is yours, or you have the permission of everyone whose rights are in it</strong> (the video, its sound and music, and the people in it).
        This applies to YouTube links as much as to uploaded files: you must own the video or have the rights holder's permission to download it and make clips from it, and you are
        responsible for keeping YouTube's terms. A video being public does not make it yours to use.
      </p>

      <h2>Permission to process your content</h2>
      <p>
        You give us a non-exclusive, worldwide, royalty-free licence to store, copy, fetch, transcribe, analyse, edit and reformat your content, and to let the companies named in
        the Privacy Policy do so for us, only as far as needed to provide and protect the service. The licence ends when the content is deleted, apart from backups and the copies
        described in the Privacy Policy. For a YouTube link, public or unlisted, what was fetched and transcribed may be reused for another person who pastes the same link, for up to
        30 days. We do not use your content to train AI models.
      </p>

      <h2>What the service makes</h2>
      <p>
        Clips, captions, transcripts and titles are made automatically and can be wrong, incomplete or unsuitable. Check them before you publish, and you are responsible for what
        you publish. Files are kept for a limited time only (clips for 30 days), so download what you want to keep: we are not a backup.
      </p>

      <h2>Videos made from an idea</h2>
      <p>
        <NewDraft /> <Confirm>whether videos from an idea are switched on</Confirm>
      </p>
      <p>
        You can type an idea, approve the script written from it, and have a video made. Its voice and pictures are made by AI, and it is marked "Made with AI". Do not remove or
        hide that mark, and when you post such a video, turn on the platform's own label for AI-made content.
      </p>
      <p>
        What you type is your content, and the permission above covers it too. The idea and script are checked automatically and may be refused, for example for naming real people
        or brands or giving advice or news. The check can miss things: read the script and watch the video before you publish it. You answer for what you post.
      </p>

      <h2>Posting to YouTube, TikTok and Facebook</h2>
      <p>
        <NewDraft /> <Confirm>whether posting is switched on, and for which platforms</Confirm>
      </p>
      <p>
        You can connect your own accounts and post clips to them. We post only what you choose, when you press the button or at the time you set. By using YouTube posting you agree
        to the{" "}
        <a href="https://www.youtube.com/t/terms" target="_blank" rel="noreferrer">
          YouTube Terms of Service
        </a>
        . Each platform's own terms and rules apply to what you post there, including those on music, paid partnerships, content for children and AI-made content. A platform can
        refuse, delay, limit or remove a post, and we cannot promise that a planned post goes up on time. Check the platform to see what is there.
      </p>

      <h2>Acceptable use</h2>
      <p>Do not use {APP_NAME} to:</p>
      <ul>
        <li>process content you have no right to use, or that infringes copyright, trade marks, privacy or publicity rights;</li>
        <li>process sexual content involving children, intimate images shared without consent, or content that is otherwise unlawful;</li>
        <li>harass, threaten or defame anyone, promote hatred or violence, or deceive people by putting words in someone's mouth or impersonating them;</li>
        <li>attack, overload or probe the service, get round its limits, or use it by automated means without our permission;</li>
        <li>make several accounts to collect welcome credits, or resell the service without our permission.</li>
      </ul>
      <p>We may refuse or remove content, and limit, suspend or close an account that breaks these terms or the law, or that puts the service or others at risk.</p>

      <h2>Reporting infringement or abuse</h2>
      <p>
        If something made with {APP_NAME} uses your work or your likeness without permission, write to {COMPANY.email} with what it is, where it is and why you have the right. We
        look into every report and may close accounts that repeatedly infringe. <Confirm>the formal copyright notice procedure and registered agent (for example under the US DMCA)</Confirm>
      </p>

      <h2>Credits</h2>
      <ul>
        <li>The service is paid for in credits. One credit stands for one US cent of our price. Credits are not money, cannot be transferred or cashed out, and free credits have no cash value.</li>
        <li>When a job starts, the estimated number of credits is set aside. You are charged as clips are delivered, and what was set aside and not used is returned when the job ends.</li>
        <li>The number of credits shown when you start a job is the most you are charged for it.</li>
        <li>
          A job that fails or that you cancel costs no more than the clips it delivered to you. The exception is a change you ask the AI for, or a script for a video from an idea: if it
          fails after the AI model has worked on it, not through our fault, you are charged what that work cost. <NewDraft />
        </li>
        <li>If jobs of yours are often cancelled or cannot be made, we may take no new ones until you buy credits or write to us.</li>
        <li>
          <strong>Credits that have been charged or bought are not refundable, except for clips you were charged for that were not delivered to you,</strong> and where the law gives
          you a right that cannot be excluded.
        </li>
        <li>Credits left in an account you delete are lost.</li>
      </ul>
      <p>
        You cannot buy credits yet. When you can, they are sold by Dodo Payments as the merchant of record, under its own terms at checkout. If a payment is refunded or disputed, the
        credits it bought are taken back; any already used are owed, and no new video can be made until they are covered. <Confirm>payment terms, taxes, any expiry of credits and the consumer right of withdrawal before credits are sold</Confirm>
      </p>

      <h2>Changes to the service and these terms</h2>
      <p>
        {APP_NAME} is new and may change, have faults or be unavailable. We may change or stop features. If we change these terms in a way that matters, we will tell you by email
        before the change takes effect; using the service after that means you accept it. If you do not, you can delete your account.
      </p>

      <h2>Ending</h2>
      <p>You can delete your account at any time on the Account page. We can end these terms, with notice where we reasonably can, if you break them or if we stop the service.</p>

      <h2>No warranty</h2>
      <p>
        The service is provided "as is" and "as available". As far as the law allows, we give no warranty of any kind, including of fitness for a purpose, accuracy, or that the
        service will be uninterrupted or that your content will not be lost.
      </p>

      <h2>Limit of liability</h2>
      <p>
        As far as the law allows, we are not liable for lost profits, revenue, data or opportunity, or for indirect or consequential loss, and our total liability arising from the
        service is limited to the greater of what you paid us in the 12 months before the claim and US $50. Nothing in these terms limits liability that cannot lawfully be limited,
        such as for death or personal injury caused by negligence or for fraud, or takes away rights you have as a consumer.
      </p>
      <p>
        If someone claims against us because of content you gave us or because you broke these terms, you will cover our reasonable losses and costs from that claim, as far as the
        law allows.
      </p>

      <h2>Law</h2>
      <p>
        These terms are governed by {COMPANY.law}. If you are a consumer, you also keep the protection of the law where you live. Questions: {COMPANY.email}.
      </p>
    </LegalPage>
  );
}
