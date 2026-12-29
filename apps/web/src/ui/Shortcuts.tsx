import { keyName, shortcutsFor, type Screen, type Shortcut } from "../lib/shortcuts";
import { Button } from ".";
import { Dialog } from "./Dialog";

/** The keys of one shortcut as keycaps, with "or" between ways of doing the same. */
function Keys({ shortcut }: { shortcut: Shortcut }) {
  return (
    <span>
      {shortcut.keys.map((key, index) => (
        <span key={keyName(key)}>
          {index > 0 ? <span className="muted small"> or </span> : null}
          <kbd>{keyName(key)}</kbd>
        </span>
      ))}
    </span>
  );
}

/** The keyboard shortcuts of a screen, read from the table they are handled from, but for those the screen does not have now (`without`, by their ids). Every one can also be done with the mouse. */
export function ShortcutsDialog({ screen, without, onClose }: { screen: Screen; without?: readonly string[]; onClose: () => void }) {
  const all = shortcutsFor(screen).filter((shortcut) => !without?.includes(shortcut.id));
  const groups = [...new Set(all.map((shortcut) => shortcut.group))];
  return (
    <Dialog title="Keyboard shortcuts" onClose={onClose}>
      {groups.map((group) => (
        <section key={group} className="shortcut-group" aria-label={group}>
          <h3>{group}</h3>
          <dl>
            {all
              .filter((shortcut) => shortcut.group === group)
              .map((shortcut) => (
                <div key={shortcut.id} className="shortcut-row">
                  <dt>{shortcut.label}</dt>
                  <dd>
                    <Keys shortcut={shortcut} />
                  </dd>
                </div>
              ))}
          </dl>
        </section>
      ))}
      <p className="muted small">They do not work while you are typing in a box. Everything here can also be done with the mouse.</p>
      <div className="dialog-actions">
        <Button variant="primary" onClick={onClose}>
          Close
        </Button>
      </div>
    </Dialog>
  );
}

/** A small link that opens the list of shortcuts, for anyone who does not know the "?" key. */
export function ShortcutsLink({ onClick }: { onClick: () => void }) {
  return (
    <Button variant="plain" className="shortcuts-link" onClick={onClick} aria-label="Keyboard shortcuts" title="Keyboard shortcuts (press ?)">
      Shortcuts
    </Button>
  );
}
