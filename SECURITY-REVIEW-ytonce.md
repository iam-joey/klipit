# Security review: p1-ytonce at 7fc7cf3 against main

Verdict: PASS (no high or medium; 1 low).

## Checked

- **Scope of the kept part.** `parts/<n>.mp4` and `.json` are under `u/<userId>/j/<jobId>/`. A render is granted its own clip's two keys (read and write) and, for an edit, the source job's two (read only). `sourcePrefix` is held to the same user by `Job::check`. Nothing goes into the shared `cache/yt/`.
- **Who can reach it.** The bucket is private. The API signs links only for keys it takes from its own rows (clips, previews, assets); none names `parts/`, and posting serves only `video_key` and `thumb_key`. No upload address the API gives out can write under `j/<jobId>/parts/`, so nobody can plant one. Guessing a key gives nothing without a signed address.
- **Trust in what is read back.** The record's size must match the file, and the file name in it is replaced by our own (`cached/<i>.mp4`), so it cannot name a path.
- **Deletion and retention.** Both go by folder: account deletion (`u/<userId>/`, repeated for a day by the purge) and "old results" (`u/<userId>/j/<jobId>/`). The parts go with them. "Export my data" lists them with the person's other files.
- **Job size limits.** `sweep` counts the parts. A usual part (about 82 s of 1080p, under 60 MB) leaves room within the job's limit.
- **Proxy counting.** Every try of the page, the sound, each part, the subtitles and the chat replay is counted, whether or not it worked. Probe: a part that left 3 MB and failed, then worked, was counted as two pages, the 3 MB and the part, exactly. A render from the kept part counts nothing; one whose kept part is the wrong size downloads again and counts it.
- **Charge.** `apps/api` is unchanged: a charge is still `MIN(price - charged, held)`. Counting more raises the job's cost and the daily caps, never the charge above the hold.

## Low

### L1. A sound download that starts over is counted only for what it grew
`download` counts the growth of the files on disk (`saved_bytes` after less before). Parts are removed before each try, so they are counted in full. The sound's partial file is kept for yt-dlp to resume. If a server refuses to resume and yt-dlp writes the file from the start, the bytes up to the old size are paid for and not counted (with 3 MB left and 2 MB brought by the next try, 0 is counted). Found by reading the code; not seen to happen, as YouTube resumes. Not worth removing the partial file for it.

## Notes, no change needed

- The orchestrator still counts at most 0.5 GB of proxy for one render step, 1 GB for an edit's or a fetch, and 4 GB for a job. A usual clip cannot reach these.
- A render that fails after taking its part from the bucket is still billed the 5 MB minimum of a failed link step.
- A second export of an edit that was made longer than the kept part downloads the longer part again, and counts it: an edit reads the first job's part, not an earlier edit's.

## Runs

- Engine and step: 1772 passed, 0 failed, 13 ignored.
- Modal: 134 tests, 9 skipped; two memory tests failed under load and passed alone (`test_runner.py`, 27 passed).
- `apps/api` is not changed by this branch and was not run.
