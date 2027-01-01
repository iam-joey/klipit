// A page whose code is fetched when it is first opened, and what is shown when that did not work: a notice in the page's place, with the way around
// (and an upload on its way) left as it was.

import { Component, createElement, lazy, type ComponentType, type ReactNode } from "react";
import { Button } from "../ui";

const failed: (() => void)[] = [];

/** `lazy`, but one that did not load can be asked for again: React keeps a failure for good, so a new one is made. */
export function lazyPage<P extends object>(load: () => Promise<ComponentType<P>>) {
  const make = () =>
    lazy(() =>
      load().then(
        (Page) => ({ default: Page }),
        (error: unknown) => {
          failed.push(() => (Now = make()));
          throw error;
        },
      ),
    );
  let Now = make();
  return (props: P) => createElement(Now as unknown as ComponentType<object>, props);
}

function tryAgain() {
  failed.splice(0).forEach((again) => again());
  // A stylesheet that did not arrive is not asked for again by the build's loader, so it is here.
  document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]').forEach((link) => {
    if (!link.sheet) link.replaceWith(link.cloneNode());
  });
}

/** Keeps a page that does not load, or draws wrongly, to its own place. Another address is another try. */
export class PageBoundary extends Component<{ at: string; children: ReactNode }, { broken: boolean }> {
  state = { broken: false };

  static getDerivedStateFromError() {
    return { broken: true };
  }

  componentDidUpdate(before: { at: string }, was: { broken: boolean }) {
    if (was.broken && before.at !== this.props.at) this.retry();
  }

  retry = () => {
    tryAgain();
    this.setState({ broken: false });
  };

  render() {
    if (!this.state.broken) return this.props.children;
    return (
      <div className="page">
        <div className="notice row spread" role="alert">
          <span>This page didn't load.</span>
          <Button onClick={this.retry}>Retry</Button>
        </div>
      </div>
    );
  }
}
