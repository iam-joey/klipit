import { Component, type ReactNode } from "react";
import { Button } from "../ui";

/** A page that draws wrongly becomes a plain notice, not a white window. (React reports the error itself; main.tsx sends it on.) */
export class ErrorBoundary extends Component<{ children: ReactNode }, { broken: boolean }> {
  state = { broken: false };

  static getDerivedStateFromError() {
    return { broken: true };
  }

  render() {
    if (!this.state.broken) return this.props.children;
    return (
      <div className="auth-page">
        <div className="auth-card" role="alert">
          <h1 className="auth-title">Something went wrong</h1>
          <p>Reload the page. Your videos and clips are safe.</p>
          <Button variant="primary" onClick={() => window.location.reload()}>
            Reload
          </Button>
        </div>
      </div>
    );
  }
}
