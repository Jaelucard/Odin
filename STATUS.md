# Odin test ledger

Development and integration are local to Jae. The Mac is a test destination only. No release or public distribution.

| Handoff | State |
| --- | --- |
| Shared interfaces | Local baseline `d798b65` from this project's `9fa2f61`. Five independent T3 worktrees started on Jae. |
| P1 | Servo 0.9.0 and minimal control candidate `5a5707d` integrated. Mac verified the eight blobs at `88d0fa9` and passed the native AppKit contract. The Servo probe is still building. |
| P2 | First form fixture and driver at `600273b`. The full workload is pending. |
| P3 | Swift policy boundary typechecked with the Swift 6.2.3 Linux container on Jae. Live unloading stays disabled until verified. |
| P4 | JSONL control interface agreed. No measured result. |
| P5 | Native AppKit shell and explicit simulation in progress. |

The 25% RAM saving at 24 tabs remains a target. No comparison is valid without the complete workload, matched Mac trials, verified Chrome Memory Saver and zero protected state loss.
