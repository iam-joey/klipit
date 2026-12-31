/** An address with nothing in it that names a person or a video: no query (one-time tokens, link signatures), no fragment, no job id. */
export const cleanAddress = (url: string): string => url.split(/[?#]/)[0].replace(/\/jobs\/[^/]+/, "/jobs/:id");
