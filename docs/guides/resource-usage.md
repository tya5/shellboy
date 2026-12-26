# Resource usage

[Guide index](README.md) - [Configuration](configuration.md) - [Search and indexing](rag.md)

These are observations of a **fake-model workload**, not product rankings or
predictions for a real model. They describe sampled process memory and observed
terminal startup, not response quality, capability, token costs or true peak memory.
Only compare agents **within the same comparison run and artifact**. Even two
jobs of one workflow are separate runners; do not combine their measurements.

Real-model token usage and prompt-cache results (paid, N=1), including Shellboy
before and after the strict-append fix (#183), are in the
[2026-11-03 benchmark report](../validation/bench-report-2026-11-03.md).

## Sources and runners

Except where another source is explicitly identified, memory and startup results
below are from [workflow run 41307629104](https://github.com/tya5/shellboy/actions/runs/41307629104),
2026-11-01 UTC, measured source commit
`5a2e8474a52928eaafd35d64c3eb29dfd6c34626`. The later comparison-branch revision
`4d6f128a` corrects documentation, not these measurements. Shellboy reports
`0.5.0`; the release executable SHA-256 in both artifacts is
`e541719c4b91eaa7b840ca56c8e9a61eee27bb2d41522f4bde4dd04bc7726a74`.

| Runner key | Job and artifact | Environment recorded by the measurement |
| --- | --- | --- |
| F | `footprint`, [Shellboy-only artifact 13084027318](https://github.com/tya5/shellboy/actions/runs/41307629104/artifacts/13084027318) | GitHub `ubuntu-latest`, Ubuntu 24.04.5, Linux x86_64, AMD EPYC 7763, 4 CPUs, 16367512 KiB RAM; started 12:45:32 UTC |
| C | `compare`, [comparison artifact 13084610570](https://github.com/tya5/shellboy/actions/runs/41307629104/artifacts/13084610570) | GitHub `ubuntu-latest`, runner `GitHub Actions 1000181815`, image `ubuntu24` / `20261026.354.1`, Ubuntu 24.04.5, Linux x86_64, AMD EPYC 7763, 4 CPUs, 16367520 KiB RAM; 12:45:52-12:49:19 UTC |

Each archive contains `result.json`, including machine details, source SHA,
settings and process samples. C also records package/release installation
provenance, executable hashes, requested models and shell tools. CPU models can
differ between workflow runs; the shared CPU name here does not make F and C a
paired comparison. Artifact retention is finite: retain downloaded JSON and its
source identifiers when citing a measurement.

## Workload and memory method

N is 1, 5, 10 or 20 conversations/sessions. Each N starts fresh processes and
workspaces; sessions persist for five rounds: list files, create `hello.txt`,
search for `fn main`, count README lines, then answer `done`. There are four
shell calls and five fixed answers per session. The loopback server supplies
deterministic replies, not model reasoning. Different protocol adapters use
Responses, Chat Completions or Anthropic Messages SSE. This is **not** the
upstream jcode script's read-title/summarize workload or its real-model results.

Memory is Linux **PSS in KiB** (1024 bytes): sum `Pss:` from
`/proc/<pid>/smaps_rollup` for all agent roots and their transitive descendants.
Shared pages are proportionally attributed by the kernel. The driver, fake
model server and sibling CLI clients are excluded. Samples are after all N
sessions finish each round, not peaks, per-session increments, RSS, or an atomic
snapshot of the machine. Process membership and PID start times are checked;
missing data or persistent churn is an error, never a zero-memory result.

### Stage 1: Shellboy alone

One `shellboy serve` owner hosts N Threads. Baseline is after creating Threads;
each round is submitted concurrently and observed complete before sampling.
The table gives all five samples, not their maximum. Do not compare F with C.

| Agent/version | Runner / date (UTC) | N | Baseline KiB | Round 1 | Round 2 | Round 3 | Round 4 | Round 5 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Shellboy 0.5.0 (`5a2e8474`) | F / 2026-11-01 | 1 | 20237 | 25488 | 25752 | 25884 | 26068 | 26132 |
| Shellboy 0.5.0 (`5a2e8474`) | F / 2026-11-01 | 5 | 20345 | 25924 | 26612 | 27060 | 30120 | 30362 |
| Shellboy 0.5.0 (`5a2e8474`) | F / 2026-11-01 | 10 | 20398 | 32160 | 33088 | 33928 | 34672 | 35004 |
| Shellboy 0.5.0 (`5a2e8474`) | F / 2026-11-01 | 20 | 20531 | 27566 | 30374 | 31326 | 32190 | 32538 |

A separate fresh-data TUI launch on F, 100x36 PTY, observed the first nonempty
completed frame at **4.465311 ms** and pasted-composer probe echo at
**64.438170 ms** after spawn. This is one observation. The probe is not sent;
the echo is an observable roundtrip bound, not an internal ready timestamp.

### Stage 2: same-run agent comparison

C runs agents sequentially on one runner, using the same five instructions and
fresh temporary HOME/XDG/workspaces. The four external-agent adapters idle three
seconds before baseline; Shellboy reuses stage 1's ready-owner/created-Threads
baseline without that fixed delay. These are **total PSS after round 5**, not baseline-subtracted or peak
values. Baselines and rounds 1-4 remain available in the comparison JSON.

| Agent/version | Runner / date (UTC) | N=1 KiB | N=5 KiB | N=10 KiB | N=20 KiB |
| --- | --- | ---: | ---: | ---: | ---: |
| Shellboy 0.5.0 (`5a2e8474`) | C / 2026-11-01 | 26127 | 27518 | 29389 | 32103 |
| Claude Code 2.1.316 | C / 2026-11-01 | 197603 | 635830 | 1144765 | 2124372 |
| Codex CLI 0.166.0 | C / 2026-11-01 | 183771 | 301773 | 467884 | 813106 |
| opencode 1.19.5 | C / 2026-11-01 | 691056 | 1023844 | 1255949 | 1599639 |
| jcode v0.99.1 (`7206efd0c`) | C / 2026-11-01 | 23912 | 32994 | 41653 | 59166 |

Every agent completed the checked workload. Claude Code, Codex and jcode made
nine requests per session; opencode made ten, including an auxiliary title
request. Shellboy made nine. These counts reflect fixture traffic, not token
consumption; the server reports synthetic usage. All workspaces contained the
expected file contents and every round returned its fixed answer.

### Startup in the comparison

C makes five separate interactive launches per agent in a 100x36 PTY with
kernel echo off. First visible means the first three alphanumeric characters
in escape-stripped output, **not a completed frame**. Input echo means the
agent-rendered probe `zqxjvk`; it is first typed at visible text and retyped
every 50 ms until observed, never submitted. Onboarding/trust dialogs are
pre-answered. Values are **median [minimum, maximum] milliseconds**.

| Agent/version | Runner / date (UTC) | First visible ms | Input echo ms |
| --- | --- | ---: | ---: |
| Shellboy 0.5.0 (`5a2e8474`) | C / 2026-11-01 | 3.477 [3.333, 3.923] | 64.974 [64.536, 65.168] |
| Claude Code 2.1.316 | C / 2026-11-01 | 388.574 [381.151, 391.198] | 457.982 [446.961, 461.404] |
| Codex CLI 0.166.0 | C / 2026-11-01 | 21.397 [21.331, 34.204] | 44.897 [38.259, 54.310] |
| opencode 1.19.5 | C / 2026-11-01 | 3302.588 [3108.376, 3495.011] | 3364.709 [3143.499, 3565.000] |
| jcode v0.99.1 (`7206efd0c`) | C / 2026-11-01 | 11.454 [11.169, 13.206] | 32.342 [30.644, 35.709] |

A startup message such as jcode's `Starting server...` can satisfy first visible
before the composer appears. Input discarded during startup is resolved only
to about 50 ms by the repeated probe. Echo detection uses the output stream or
the cell decoder recorded in JSON. F's completed-frame/paste method and C's
generic typed-probe method are different: their Shellboy startup figures are
not interchangeable. Neither establishes physical-terminal or IME behavior.

Both F (`footprint.py`) and C (`compare.py`) launch Shellboy's interactive
binary with a fresh temporary data directory; neither prestarts a separate
`serve` process for startup samples. At the measured SHA, the interactive
process initializes the owner, control and endpoint before entering the
conversation UI. The spawn-to-composer-echo observations therefore include
owner startup; first visible text can instead be the startup screen and does not
prove that owner initialization has completed. This differs from the memory
workload, which explicitly starts `serve` before creating Threads.

The C input-echo figure is spawn-to-echo, not keystroke-to-echo latency. The
harness retypes the probe every 50 ms; in Shellboy's five samples it wrote the
probe twice. At the measured SHA ordinary input is ignored on the startup screen.
The saved artifact does not record each probe write time or the composer-ready
time, so neither the pure typing latency nor an exact breakdown of 65 ms can be
inferred. The retry interval may affect the observation.

## December 26, 2026: repeated Ubuntu comparison (#784)

[Workflow run 52025122374](https://github.com/tya5/shellboy/actions/runs/52025122374)
used harness commit `52f0d6269feb9cbc074f5d444dc9f80cad863baf` on one GitHub
Ubuntu 24.04.5 x86-64 runner (Intel Xeon Platinum 8573C, four CPUs). It used
published, digest-pinned Linux executables, including Shellboy 0.31.0, not a
Core build from the harness commit. The [raw JSON](../validation/bench/2026-12-26-ubuntu-agent-comparison.json)
contains archive digests, executable hashes, process trees, observations, and
failure evidence. The run is marked failed because it did not produce all six
configurations; four independently completed all twelve cases each.

The five fixed rounds use a deterministic fake model over loopback. Three fresh
cases per N report **min / median / max** of the observed in-flight process-tree
PSS maxima in **KiB** (target sampling interval: 100 ms). These are not true
peaks or a ranking. Features differ: Shellboy has no sandbox, approvals and
sandboxing were not part of this fixture, and no provider credentials or real
inference were used. This measures Linux and short sessions only. Long real
histories, ordinary defaults and startup were not measured in this run.

| Agent / topology | Version | N=1 | N=5 | N=10 | N=20 |
| --- | --- | ---: | ---: | ---: | ---: |
| Shellboy | 0.31.0 | Not measured | Not measured | Not measured | Not measured |
| Claude Code | 2.1.358 | 149410 / 153061 / 153354 | 279127 / 279240 / 281240 | 417892 / 418464 / 423146 | 690886 / 696875 / 698123 |
| Codex CLI, per session | 0.180.0 | 185588 / 186484 / 186840 | 301736 / 302557 / 303151 | 450381 / 450989 / 452032 | 741138 / 741833 / 745373 |
| Codex CLI, shared | 0.180.0 | 186600 / 186840 / 188620 | 208220 / 208720 / 208752 | 224868 / 226396 / 226424 | 250132 / 250884 / 251288 |
| OpenCode | 1.19.6 | 593651 / 593680 / 596175 | 861183 / 905711 / 920863 | 1266087 / 1267779 / 1273935 | 1686490 / 1736291 / 1843746 |
| jcode | 1.11.7 | Not measured | Not measured | Not measured | Not measured |

Shellboy's first case failed the exact saved-answer check; the run did not
establish whether the answer was absent or the read/check was wrong. jcode's
pinned archive matched its release digest but the installer did not find a
regular member named `jcode`, so jcode did not start. Neither row uses a partial,
zero, or old measurement.

For context, the November run below used the same fixed prompts and repeat
summary but different executables and an AMD runner. At N=20 the observed
medians (KiB) changed from 2,113,556 to 696,875 for Claude Code, 805,362 to
741,833 for per-session Codex, 246,248 to 250,884 for shared Codex, and
1,866,010 to 1,736,291 for OpenCode. These are differences between runs, not
isolated effects of releases or a Shellboy trend. Compare memory figures only
within a run; the missing Shellboy row cannot support a fresh README claim.

## Repeated in-flight observations (#151)

[Workflow run 41405053536](https://github.com/tya5/shellboy/actions/runs/41405053536)
completed with [comparison artifact 13123328064](https://github.com/tya5/shellboy/actions/runs/41405053536/artifacts/13123328064)
at source `96f06c1c4e964096ac259ddc0e5a5c6b8e6cf558`. This is a separate run
from F, C and stage 4: compare only values within this artifact. The compare job
ran on GitHub Ubuntu 24.04.5, Linux x86_64, EPYC 7763, 4 CPUs and 16367524 KiB
RAM. All six configurations completed the same loopback fake-model workload.
Versions: Shellboy 0.6.1, Codex CLI 0.166.0, Claude Code 2.1.316, opencode
1.19.5 and jcode v0.99.1 (`7206efd0c`). Executable hashes, process settings
and individual samples are in JSON.

For each N, three independent cases use fresh processes and data. The observer
samples the process-tree PSS approximately every 100 ms during the five rounds.
Each cell is **minimum / median / maximum** across the three case-level observed
maxima, in KiB. These are sampled maxima, not estimates of true peak memory:
short peaks can be missed; sampling adds overhead, and machine load can vary.
Across the 12 cases per configuration, the observer recorded three churn
failures for Shellboy and two for opencode; the other configurations recorded
none. Failed snapshots are not zeros, and each listed case has valid samples.
These observations are not comparable to the earlier after-round snapshots.

| Agent / topology | N=1 | N=5 | N=10 | N=20 |
| --- | ---: | ---: | ---: | ---: |
| shellboy | 26399/26519/26944 | 28221/28512/28900 | 28219/30039/30159 | 33226/33523/35054 |
| codex-shared | 165860/167012/167148 | 193056/194448/195476 | 213112/214656/215372 | 244960/246248/262262 |
| claude-code | 196437/196618/196624 | 630980/633328/640023 | 1116269/1118952/1123489 | 2100471/2113556/2120364 |
| codex | 165460/167280/167600 | 316069/317004/317161 | 467407/468459/481157 | 804845/805362/807729 |
| opencode | 834220/879671/899910 | 1088791/1190083/1208550 | 1464859/1528562/1612290 | 1800306/1866010/2001567 |
| jcode | 23465/24158/24477 | 32732/32834/33258 | 41392/41678/41840 | 60490/61504/61614 |

`codex-shared` is one app-server hosting N independent Threads; `codex` is N
app-servers with one Thread each. These are different process topologies, not
proof of equivalent isolation or features. Other configuration caveats below
still apply. Three repeats on shared CI hardware do not establish a ranking.

The measured implementation and detailed procedure are preserved at the exact
source SHA, including [the benchmark README](https://github.com/tya5/shellboy/blob/96f06c1c4e964096ac259ddc0e5a5c6b8e6cf558/scripts/bench/README.md)
and [workflow](https://github.com/tya5/shellboy/blob/96f06c1c4e964096ac259ddc0e5a5c6b8e6cf558/.github/workflows/ci.yml).
That revision runs `compare.py --repeats 3` with both Codex topologies; the
current main script does not necessarily have this option. To reproduce, use a
disposable Linux environment and the pinned historical revision and its
workflow; the fake-model run uses no provider credentials, although installing
pinned agents requires network access. The artifact preserves the raw samples,
churn counts, fixture outcomes and provenance; retention is finite.

### TUI-hosted workload observations (#151 objection 7)

[Run 41526337673](https://github.com/tya5/shellboy/actions/runs/41526337673),
at source `1e7ddd1e17fc1d2ebfefa19388f3f4275b6859ab`, recorded both `serve`
and a TUI-hosted owner on Ubuntu 24.04.5 x86_64, EPYC 7763, with the same
five-instruction loopback fake-model workload. Each N used three independent
cases. All 12 Shellboy cases completed. Each cell below is **minimum / median /
maximum** of the three case-level observed in-flight PSS maxima, in KiB,
sampled approximately every 100 ms; short peaks can be missed.

| N | `serve` observed maximum PSS KiB | TUI-hosted owner observed maximum PSS KiB |
| ---: | ---: | ---: |
| 1 | 25,493 / 25,521 / 26,407 | 20,730 / 20,851 / 20,873 |
| 5 | 27,864 / 28,114 / 29,824 | 24,464 / 25,046 / 25,170 |
| 10 | 29,462 / 32,720 / 32,822 | 26,412 / 27,132 / 27,268 |
| 20 | 34,071 / 34,223 / 34,627 | 28,564 / 28,576 / 28,829 |

The TUI itself hosts its owner; it does not attach to a separately running
`serve`. These are different owners and independent cases, not simultaneous
samples: **the difference is not a TUI increment**, a saving, or an improvement.
In particular, the N=20 medians 34,223 and 28,576 KiB do not isolate TUI cost.
Do not combine this table with the preceding run or interpret it as true peak
memory, current-version performance, or a product ranking.

The **compare job and overall run failed**, despite the completed Shellboy
cases. Per-session Codex process-tree churn prevented a stable baseline PSS
snapshot after ten attempts, before any fake-model request in the failed case.
These are partial results from a failed comparison, not a successful full
comparison. Source and case status are preserved in
[artifact 13181231326](https://github.com/tya5/shellboy/actions/runs/41526337673/artifacts/13181231326).

A later, separate [run 41553439861](https://github.com/tya5/shellboy/actions/runs/41553439861)
at source `2669c1ba59eadce04a1b800bc12e56c34606ae4c` **passed compare** and
completed all agents, as recorded in the
[2026-11-03 report](../validation/bench-report-2026-11-03.md). That is not a
rerun of the TUI-hosted experiment and does not replace or repair the failed
run above; it also does not establish that process churn is resolved. No new
benchmark was performed for this documentation update.

## Stage 4: Request bytes and storage

These observations come from [workflow run 41381063988, attempt 2](https://github.com/tya5/shellboy/actions/runs/41381063988/attempts/2),
[comparison artifact 13113493939](https://github.com/tya5/shellboy/actions/runs/41381063988/artifacts/13113493939),
measured source SHA `8d3201e398c0fcb21d53eb6fc8e54424da6b7c04`. The compare job ran
2026-11-02 03:21:16-03:24:44 UTC on GitHub Ubuntu 24.04.5, Linux x86_64,
AMD EPYC 7763, 4 CPUs and 16367512 KiB RAM (image `ubuntu24/20261026.354.1`).
Versions are Shellboy 0.6.0, Claude Code 2.1.316, Codex CLI 0.166.0, opencode
1.19.5 and jcode v0.99.1 (`7206efd0c`). The Shellboy executable SHA-256 is
`5cf95a24c9b7b21e20673db92b0f0467f5321d26af097da60e6eaf07996ed986`;
other executable hashes, settings and installation sources are in the artifact.
The first attempt did not complete: Codex N=20 encountered changing process
membership during all PSS snapshots. The second attempt reran the compare job on
the same source SHA and completed; the two attempts used separate runners.

The loopback server records the actual HTTP POST body bytes, including auxiliary
requests; no request content is retained. Total, first and last refer to each
conversation's requests in receipt order. The table reports the median across N
conversations **within this one run**, not repeated-run variability; an even-N
median can be a half byte. The artifact has every request and conversation.
Session identity comes from Shellboy's Thread context, opencode's session ID
header, or an unambiguous fixture workspace path for the other agents. Every
request in this run was attributed; unassignable requests are `unknown`, never
zero or an estimated allocation. These are bytes, not provider tokens. Fake-model
usage is synthetic, and real-model token usage and run-to-run variability remain
unverified (#151). Compare rows only within this artifact, not against the older
F/C measurements above.

Storage is the logical size and count of files under each agent's temporary
HOME/XDG and explicit data/runtime directories immediately after round five,
before shutdown. Shellboy includes its data directory (DB and WAL); workspace
files and externally installed executables are excluded. Hard-linked files are
counted once; symlinks are counted without following their targets. Temporary
configuration and caches are included. Background writes can occur during the
walk, so this is not an atomic or peak observation. Missing or unreadable roots
are errors, not zero. The N=1 and N=5 Codex and opencode results also show why a
single observation does not establish a smooth trend or product ranking.

| Agent | N | Total per conversation, median bytes | First, median bytes | Last, median bytes | Storage bytes | Files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| shellboy | 1 | 85130 | 5501 | 13439 | 4931854 | 6 |
| shellboy | 5 | 85150 | 5501 | 13443 | 5263678 | 6 |
| shellboy | 10 | 85145 | 5501 | 13442 | 5878270 | 6 |
| shellboy | 20 | 85168.5 | 5502.5 | 13445.5 | 6967830 | 6 |
| claude-code | 1 | 421354 | 45847 | 47692 | 164209 | 7 |
| claude-code | 5 | 421378 | 45847 | 47698 | 816647 | 23 |
| claude-code | 10 | 421378 | 45847 | 47698 | 1632189 | 43 |
| claude-code | 20 | 421399 | 45848 | 47702 | 3263816 | 84 |
| codex | 1 | 367778 | 39401 | 42242 | 5984035 | 98 |
| codex | 5 | 367823 | 39401 | 42254 | 94545903 | 5539 |
| codex | 10 | 367830 | 39401 | 42255 | 95400101 | 5569 |
| codex | 20 | 367864 | 39402 | 42263 | 106890235 | 5629 |
| opencode | 1 | 300796 | 2540 | 33817 | 120000617 | 1098 |
| opencode | 5 | 300820 | 2540 | 33823 | 154520962 | 2604 |
| opencode | 10 | 300836 | 2540 | 33825 | 154622723 | 2535 |
| opencode | 20 | 300852.5 | 2540 | 33829.5 | 149552318 | 1932 |
| jcode | 1 | 470072 | 51123 | 53188 | 301658 | 20 |
| jcode | 5 | 470096 | 51123 | 53194 | 1220443 | 44 |
| jcode | 10 | 470096 | 51123 | 53194 | 2367736 | 74 |
| jcode | 20 | 470116 | 51123.5 | 53198 | 4667735 | 134 |

## Process and feature differences

These settings matter when interpreting the numbers. They are **not an
ablation study** proving which feature caused a difference. The workload does
not establish that the products implement equivalent capabilities.

| Agent | Measured process shape | Exercised features and non-default settings |
| --- | --- | --- |
| Shellboy | One `serve` owner, N Threads | The model has only the shell tool; other operations go through its CLI. Embeddings use a configured external API, not a model loaded into the executable; no embedding/indexing is run here. Provider retries off; OSC52 clipboard output drained, bell off. |
| Claude Code | N native `claude -p` processes, stream-JSON input/output | The fake model calls `Bash`, not the rest of its tool surface. `bypassPermissions`; nonessential traffic and updater disabled; dummy credentials and preaccepted onboarding/trust. |
| Codex CLI | N native `codex app-server` processes, one Thread each | JSON-RPC adapter calls `exec_command`. Approval `never`, sandbox `danger-full-access`, retries off. Sandbox helper overhead is therefore absent; any other live descendants in a sample are included. The Node npm launcher is skipped. |
| opencode | One `opencode serve`, N sessions | Adapter calls `bash`; one auxiliary title request per session. Permissions allow, sharing/updater off, model/LSP downloads off. The provider SDK is loaded at runtime; any package fetch is included in startup. |
| jcode | One `jcode serve`, N sessions via debug socket | Adapter calls `bash`. Memory feature disabled (`JCODE_MEMORY_ENABLED=0`); telemetry off; update/self-development off. No claim is made for its default memory/embedding features. |

Process shapes are adapter choices, not claims that a product requires that
many processes or that all supported configurations were tested.

Approvals and sandboxes are disabled for this comparison, because the fixed
workload writes a file and Shellboy does not provide a sandbox. This removes
safety-system costs; it is not a recommended deployment configuration. Use a
trusted disposable Linux VM. Temporary HOME and dummy keys do **not** constitute
an OS security boundary. No real provider account, credential or paid model is
used; installing pinned packages needs network access. Other products' default
features, resident embedding models and tool surfaces are not normalized or
otherwise measured. Real-model latency, context growth, reasoning, long sessions,
default-install behavior and OS-wide resource use are outside these results.

## Reproduce

For the December comparison, see the [pinned installer and loopback-only workflow](../../scripts/bench/README.md).

For the historical installation and commands below, use a checkout of the specific historical run (not current main).
From a source checkout on Linux x86_64, in Bash, using the pinned Rust toolchain, Python 3.11+,
Node/npm (recorded run: Node 22.23.4, npm 10.9.9) and ordinary Unix tools.
Use a fresh checkout of the measured source SHA above to recreate that setup;
record the run and source separately if making another observation:

```bash
cargo build --locked --release --bin shellboy
work=$(mktemp -d)
python3 scripts/bench/footprint.py --binary target/release/shellboy --out "$work/footprint.json"
python3 scripts/bench/install_agents.py "$work/agents"
mapfile -t agents < "$work/agents/agents.args"  # Bash, Linux
python3 scripts/bench/compare.py --agent shellboy=target/release/shellboy "${agents[@]}" \
  --provenance "$work/agents/provenance.json" --out "$work/comparison.json"
```

The installer uses a private npm prefix/cache/HOME, pins the versions above,
checks the jcode release checksum, and records provenance; it does not log in.
Output paths must not exist. The scripts do not rebuild automatically. Use
`--sessions 1 5` for a smaller memory observation or `--startup-runs` to change
the comparison repetition count. A new observation is not expected to reproduce
these exact numbers. Compare agents only inside that new comparison JSON.

Alternatively, on a branch containing both runners:

```sh
gh workflow run ci.yml --ref YOUR_BRANCH -f footprint=true
gh run download RUN_ID --name agent-comparison-linux-SOURCE_SHA --dir comparison-run
gh run download RUN_ID --name shellboy-footprint-linux-SOURCE_SHA --dir footprint-run
```

Do not use a transport `--smoke` run as PSS evidence. jcode smoke/startup is
refused off Linux because a macOS first launch was observed to register a
launchd hotkey agent outside temporary HOME. See the source checkout's
[`scripts/bench/README.md`](../../scripts/bench/README.md) for exact settings,
snapshot retries and workload provenance. Inspect `status`, `smoke`, source
SHA, versions, `machine`, `config`, `processes` and request/answer counts before
using a JSON result; do not replace errors with zero or compare partial cases.
