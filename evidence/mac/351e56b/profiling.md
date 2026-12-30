# Where Odin retained memory on the Mac

Odin had two separate costs that grew with the number of tabs. Servo allocated
a renderer for every live WebView. AppKit also kept the last image drawn for
each hidden tab. These diagnostics identify the costs. Only the five-pair
`final` series can establish savings against Chrome.

## Servo

We compared the signed, media-enabled ARM64 libraries on one M2 Pro Mac.
The same Python host opened the 24 loopback fixtures in order, using a
2560 by 1440 backing surface at 2x scale. It serviced frame requests and freed
the returned pixels. Each number is the median of three 250 ms-spaced macOS
physical footprint readings for that host. This test excludes AppKit and the
product policy. It samples a single load sequence per build.

| Open tabs | [Separate renderers](engine-8b43d67.csv) | [Shared renderer](engine-34f6440.csv) |
| ---: | ---: | ---: |
| 1 | 194.80 MiB | 161.74 MiB |
| 2 | 334.44 MiB | 175.80 MiB |
| 4 | 608.99 MiB | 189.85 MiB |
| 8 | 1,148.27 MiB | 227.02 MiB |
| 16 | 2,192.08 MiB | 252.13 MiB |
| 24 | 3,192.84 MiB | 288.02 MiB |

A separate `footprint` reading at 24 tabs attributed 2,875.06 MiB to
IOAccelerator, unmapped graphics and IOSurface on
`8b43d67b7b3aacbfd1f23f06c38350222b8f40bb`. That was 90.6% of the process.
On `34f6440b9430fb46f114a4108ca7cc24a4973d69` these categories totaled
109.98 MiB. All 24 documents remained live. Timer, transfer and media checks
passed. The fix shares the rendering context, preserves per-view sizes and
clips, translates input to each pane and reads back only the requested pixels.

The [split check](split-34f6440.json) and [disconnected recovery check](split-disconnect-34f6440.json)
each matched 1,749,294 RGB pixels per pane against the earlier release. The
comparison covers the web content inside each pane. Window chrome can differ.

## AppKit

The [full window](full-34f6440.csv) on the same intermediate build still
used 716.37 MiB after the unpaced 24-tab work sequence. The [minimal
window](minimal-34f6440.csv) used 700.57 MiB. These are diagnostic points
after the actions. They exclude the timed collection window.

In both cases `vmmap` reported one live large allocation per tab at 1, 8,
16 and 24 tabs. The full window retained 24 buffers of 2560 × 1440 × 4 bytes,
or 337.50 MiB. The minimal window's shorter viewport used 873 memory pages
of 16 KiB per frame, or 327.38 MiB in total. Empty allocator regions and
reclaimable surfaces were counted separately. Neither explained the live
allocations.

A standalone Swift check reproduced the retention with layer-backed views.
Clearing the Swift image and detaching the view left 24 pixel providers live
after 72 frames. Drawing the same images to a plain bitmap released all 72.
The next build, `351e56b79815b37564a031acf225d02c04030b84`, clears the layer
contents as well. Newly opened views start with the last known viewport,
and the workspace sets their final bounds before attachment. This avoids
temporary backing sizes during tab switches.

The [release regression](surface_release.py) compiles the real Swift surface
with a test engine and a C provider that counts releases. It draws a
different image at each visit to 24 views and checks five pixels on the first
redraw. Both versions passed all 360 pixel checks. The [control](surface-34f6440.json)
released 48 of 72 buffers. The [candidate](surface-351e56b.json) released
all 72 and every clear returned the live count to zero. In a separate
instrumented run of the same layered case, the process footprint after
72 frames fell from [373.17 MiB](memory-34f6440.csv) to
[49.09 MiB](memory-351e56b.csv). These readings cover the offscreen test
process only.

Run from the repository root on macOS with Xcode and a fresh output path.

```sh
python3.12 -B evidence/mac/351e56b/surface_release.py --source "$PWD" --out out/surface-release
```

## Full window after both fixes

We repeated the full-window diagnostic with the signed, media-enabled
application at 1280 by 800 points and 2x scale. Each entry is the median of
three process footprint readings 250 ms apart. Each build ran the sequence
once. These readings measure Odin alone, outside the scored comparison.

| Checkpoint | [Shared renderer](full-34f6440.csv) | [Shared renderer and layer cleanup](full-351e56b.csv) |
| --- | ---: | ---: |
| 1 open tab | 249.81 MiB | 250.25 MiB |
| 8 open tabs | 705.69 MiB | 353.43 MiB |
| 16 open tabs | 944.51 MiB | 379.77 MiB |
| 24 open tabs | 1,053.98 MiB | 418.55 MiB |
| After preparation | 802.77 MiB | 390.21 MiB |
| After 72 actions | 716.37 MiB | 391.19 MiB |
| Five seconds later | 716.65 MiB | 419.46 MiB |

The final build retained one 14.06 MiB frame at every checkpoint.
Releasing the other 23 frames accounts for 323.44 MiB of the 325.17 MiB
drop after the actions. At that checkpoint the number of IOSurface regions
also fell from 69 to four. Region counts and memory totals describe
different aspects of the same process and should be read separately.

The [24-tab smoke test](smoke-24.json) recorded 72 successful actions and
zero returns to deactivated tabs. Both the [split view](split-351e56b.json)
and [recovered split view](split-disconnect-351e56b.json) matched every
compared pixel in both panes on the reference build.
