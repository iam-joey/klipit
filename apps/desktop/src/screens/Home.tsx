import { APP_NAME } from "../lib/steps";
import { Card, PageHeader } from "../ui";

/** Phase 11 builds Home. Until then: a screen that says so. */
export function Home() {
  return (
    <div className="page">
      <PageHeader title="Home">You’re set up and ready.</PageHeader>
      <Card>
        <h2>Home arrives in the next phase</h2>
        <p className="muted" style={{ marginTop: 6 }}>
          This is where you’ll paste a video link and watch {APP_NAME} turn it into clips. For now, check the Library and Settings.
        </p>
      </Card>
    </div>
  );
}
