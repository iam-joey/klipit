/**
 * Dodo appends `payment_id`, `status` and the buyer's `email` to the way back to the account page. All of it is taken out
 * of the address, before anything else reads it: it would stay in the history. Gives the query the account page should
 * have instead, or null when the one it has is fine.
 */
export function cleanedReturn(search: string): string | null {
  // `startsWith`: also when what was appended began with a second `?`.
  const clean = new URLSearchParams(search).get("checkout")?.startsWith("returned") ? "?checkout=returned" : "";
  return clean === search ? null : clean;
}
