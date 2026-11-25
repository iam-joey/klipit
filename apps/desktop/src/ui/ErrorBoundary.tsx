import { Component, type ErrorInfo, type ReactNode } from "react";
import { useBridge } from "../context";
import type { Bridge, Problem } from "../bridge/types";
import { logRenderError } from "../lib/log";
import { ProblemPanel } from "../screens/ProblemPanel";

const BROKEN: Problem = {
  code: "unexpected",
  message: "Something went wrong in the window.",
  fix: "Close the app and open it again. If it keeps happening, press Send report.",
  subject: null,
  detail: null,
};

class Boundary extends Component<{ bridge: Bridge; children: ReactNode }, { broken: boolean }> {
  state = { broken: false };

  static getDerivedStateFromError() {
    return { broken: true };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    logRenderError(this.props.bridge, error, info.componentStack);
  }

  render() {
    return this.state.broken ? (
      <div className="main">
        <div className="page">
          <ProblemPanel problem={BROKEN} />
        </div>
      </div>
    ) : (
      this.props.children
    );
  }
}

/** Whatever the screens draw wrongly is written to the log and replaced by a plain notice, not a white window. */
export function ErrorBoundary({ children }: { children: ReactNode }) {
  return <Boundary bridge={useBridge()}>{children}</Boundary>;
}
