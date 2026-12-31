#!/usr/bin/env python3
"""A stand-in for yt-dlp for the local stack: it never touches the network. Every "YouTube video" is the one file given with
--fixture, under the id of the link that was asked for. It answers what the engine asks of yt-dlp: the details of a video,
its sound, and a part of its picture. Started by scripts/dev-stack.mjs through CLIPKIT_YTDLP.

A video whose id starts with "private" is refused the way YouTube refuses a private one."""

import argparse
import json
import re
import subprocess
import sys


def main() -> int:
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    parser.add_argument("--fixture", required=True)
    parser.add_argument("--dump-single-json", action="store_true")
    parser.add_argument("--skip-download", action="store_true")
    parser.add_argument("--load-info-json")
    parser.add_argument("--download-sections")
    parser.add_argument("--print")
    parser.add_argument("-o")
    args, rest = parser.parse_known_args()

    link = rest[rest.index("--") + 1] if "--" in rest else ""
    if args.load_info_json:
        with open(args.load_info_json) as saved:
            video_id = json.load(saved)["id"]
    else:
        found = re.search(r"(?:v=|youtu\.be/|shorts/)([A-Za-z0-9_-]{11})", link)
        if not found:
            print("ERROR: [generic] not a video link", file=sys.stderr)
            return 1
        video_id = found.group(1)
    if video_id.startswith("private"):
        print(f"ERROR: [youtube] {video_id}: Private video. Sign in if you've been granted access to this video", file=sys.stderr)
        return 1

    probe = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-of", "json", "-show_format", "-show_streams", args.fixture]))
    picture = next(stream for stream in probe["streams"] if stream["codec_type"] == "video")
    if args.dump_single_json:
        num, den = picture["avg_frame_rate"].split("/")
        print(json.dumps({
            "id": video_id, "extractor_key": "Youtube", "title": f"Fake video {video_id}", "channel": "Fake channel",
            "duration": float(probe["format"]["duration"]), "width": picture["width"], "height": picture["height"],
            "fps": float(num) / float(den or 1), "is_live": False,
        }))
        return 0
    if args.skip_download:
        return 0  # No subtitles, no chat.

    if not args.o:
        print("ERROR: nothing the stand-in knows was asked", file=sys.stderr)
        return 1
    ffmpeg = ["ffmpeg", "-nostdin", "-v", "error", "-y"]
    if args.download_sections:
        start, end = (float(x) for x in args.download_sections.lstrip("*").split("-"))
        out = args.o.replace("%(ext)s", "mp4")
        subprocess.check_call(ffmpeg + ["-ss", str(start), "-to", str(end), "-i", args.fixture,
                                        "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-b:a", "96k", out])
    else:
        out = args.o.replace("%(ext)s", "m4a")
        subprocess.check_call(ffmpeg + ["-i", args.fixture, "-vn", "-c:a", "aac", "-b:a", "96k", out])
    if args.print:
        print(args.print.replace("after_move:", "").replace("%(filepath)s", out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
