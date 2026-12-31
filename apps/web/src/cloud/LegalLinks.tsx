import { Link } from "react-router-dom";
import { paths } from "./paths";

/** The foot of every page. */
export function LegalLinks() {
  return (
    <nav className="legal-links" aria-label="Legal">
      <Link to={paths.privacy}>Privacy</Link>
      <Link to={paths.terms}>Terms</Link>
    </nav>
  );
}
