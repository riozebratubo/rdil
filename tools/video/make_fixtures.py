"""Makes rdil-video's test videos (crates/rdil-video/tests/data) with an ffmpeg CLI.

    python tools/video/make_fixtures.py [path-to-ffmpeg]

- redblue.mp4: 64x48, 10 fps, 2 s: red for the first second, blue for the second (so a
  seek's landing shows), H.264 (keyframes every 5 frames) with a stereo AAC 440 Hz tone.
- turned.mp4: the same stream, marked to be shown turned 90 degrees (a phone's portrait
  video): upright it is 48x64.
- silent.webm: 32x32 VP9 green, 1 s, no sound.
- quarters.mp4: 320x240, 30 fps, 2 s, H.264: red and green over blue and white, large
  enough for a GPU's decoder; quarters-turned.mp4 the same stream marked to be turned.

The decoders and demuxers used are in DIL's FFmpeg build (dil/video/build_ffmpeg.sh).
"""
import os
import shutil
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
out = os.path.normpath(os.path.join(here, "..", "..", "crates", "rdil-video", "tests", "data"))
ff = sys.argv[1] if len(sys.argv) > 1 else shutil.which("ffmpeg")
if not ff:
    sys.exit("no ffmpeg: pass its path")
os.makedirs(out, exist_ok=True)


def run(*args):
    subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


rb = os.path.join(out, "redblue.mp4")
run("-f", "lavfi", "-i", "color=c=red:s=64x48:r=10:d=1",
    "-f", "lavfi", "-i", "color=c=blue:s=64x48:r=10:d=1",
    "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2",
    "-filter_complex", "[0][1]concat=n=2:v=1:a=0[v]", "-map", "[v]", "-map", "2",
    "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "5", "-bf", "0", "-c:a", "aac", "-ac", "2", "-b:a", "48k",
    "-map_metadata", "-1", "-movflags", "+faststart", rb)
run("-display_rotation", "90", "-i", rb, "-c", "copy", "-map_metadata", "-1", os.path.join(out, "turned.mp4"))
run("-f", "lavfi", "-i", "color=c=lime:s=32x32:r=10:d=1", "-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p",
    "-b:v", "50k", "-map_metadata", "-1", os.path.join(out, "silent.webm"))
q = os.path.join(out, "quarters.mp4")
run("-f", "lavfi", "-i", "color=c=white:s=320x240:r=30:d=2",
    "-vf", "drawbox=0:0:160:120:red:fill,drawbox=160:0:160:120:lime:fill,drawbox=0:120:160:120:blue:fill",
    "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "30", "-colorspace", "smpte170m", "-color_range", "tv",
    "-map_metadata", "-1", "-movflags", "+faststart", q)
run("-display_rotation", "90", "-i", q, "-c", "copy", "-map_metadata", "-1", os.path.join(out, "quarters-turned.mp4"))
for n in sorted(os.listdir(out)):
    print(n, os.path.getsize(os.path.join(out, n)))
