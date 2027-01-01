import { Link } from "react-router-dom";
import { PageHeader } from "../ui";
import { JobList } from "./JobList";
import { NewVideo } from "./NewVideo";
import { paths } from "./paths";
import { useServices } from "./services";
import { useUser } from "./session";

/** What else there is, each only while it is offered. */
function More() {
  const { brand, posting } = useServices();
  const user = useUser();
  const links: [string, string][] = [];
  if (user.faceless) links.push([paths.faceless, "Make a video from an idea"]);
  if (posting && user.posting?.length) links.push([paths.account, "Connect accounts to post"]);
  if (brand && user.editor) links.push([paths.templates, "Your logo and colours"]);
  return links.length ? (
    <nav className="more-row" aria-label="More">
      <span className="muted small">More</span>
      {links.map(([to, words]) => (
        <Link key={to} className="btn" to={to}>
          {words}
        </Link>
      ))}
    </nav>
  ) : null;
}

export function Home() {
  return (
    <div className="page">
      <PageHeader title="Home">What would you like to make?</PageHeader>
      <NewVideo />
      <More />
      <JobList />
    </div>
  );
}
