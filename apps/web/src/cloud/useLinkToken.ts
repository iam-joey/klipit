import { useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";

/**
 * The one-time token of an emailed link (`?token=` or `#token=`). It is taken out of the address at once, so it is not left in the history
 * (docs/security/phase1-requirements.md, A10).
 */
export function useLinkToken(path: string): string | null {
  const { search, hash } = useLocation();
  const [token] = useState(() => new URLSearchParams(search).get("token") ?? new URLSearchParams(hash.slice(1)).get("token"));
  const navigate = useNavigate();
  useEffect(() => void navigate(path, { replace: true }), [navigate, path]);
  return token;
}
