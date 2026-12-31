"""Runs on the PC: python footage/review.py renders/x.mp4 → look/overview.jpg, look/seams.jpg and the cadence of the pictures."""
import subprocess, sys
import numpy as np

film = sys.argv[1]
run = lambda *a: subprocess.run(["ffmpeg", "-y", "-v", "error", *a], check=True, capture_output=True).stdout
run("-i", film, "-vf", "fps=2,scale=384:-2,tile=10x9:padding=4", "-frames:v", "1", "-q:v", "2", "look/overview.jpg")
seams = [119, 238, 246, 262, 470, 477, 479, 480, 482, 490, 588, 596, 604, 612, 1662, 1674, 1678, 1680, 1684, 1692, 2099, 2101, 2104, 2110, 2288, 2292, 2294, 2296, 2372, 2380, 2392, 2400, 2424, 2434, 2444, 2456]
pick = "+".join(f"eq(n\\,{n})" for n in seams)
run("-i", film, "-vf", f"select='{pick}',scale=480:-2,tile=6x6:padding=4", "-fps_mode", "passthrough", "-frames:v", "1", "-q:v", "2", "look/seams.jpg")
raw = run("-i", film, "-vf", "scale=160:90,format=gray", "-f", "rawvideo", "-")
frames = np.frombuffer(raw, np.uint8).reshape(-1, 90, 160).astype(int)
still = np.abs(np.diff(frames, axis=0)).mean((1, 2)) < 0.2  # Under this it is only compression.
runs, start = [], None
for i, s in enumerate(list(still) + [False]):
    if s and start is None: start = i
    if not s and start is not None:
        if i - start > 20: runs.append((round(start / 60, 2), round(i / 60, 2)))
        start = None
print(len(frames), "frames; still for more than 1/3 s:", runs)
for name, a, b in (("60 FPS at full speed", 5, 100), ("60 FPS at quarter speed", 170, 238), ("240 FPS at quarter speed", 520, 580), ("ride", 1740, 1790)):
    print(name, "new pictures per second:", round(60 * (1 - still[a:b].mean()), 1))
