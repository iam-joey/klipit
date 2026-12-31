import { APP_NAME } from "../lib/steps";
import { PageHeader } from "../ui";
import { JobList } from "./JobList";
import { NewVideo } from "./NewVideo";

export function Home() {
  return (
    <div className="page wide">
      <PageHeader title="Home">Paste a YouTube link or upload a video, and {APP_NAME} makes the clips.</PageHeader>
      <NewVideo />
      <JobList />
    </div>
  );
}
