# HTML module boundary — bounded qualification

`Node::Html` is executable content, not a passive document. Both frames have opaque
origins and `sandbox="allow-scripts"`; neither has the host's origin. The outer
frame contains only a trusted relay. Its `frame-src blob:` policy constrains the
inner frame's navigations, including JavaScript assignment and refresh. The inner
HTML also receives the existing, intersected host CSP. A click handler alone is
not a navigation boundary.

Only messages from the relay's parent and its one child are forwarded. The host
still checks the relay's window identity, validates declared intentions, projects
data, and asks its existing approval gate for sensitive intentions. A
`this:result` remains an acknowledgement of delivery, not proof of execution.
The host revokes its Blob URL and removes its message listener on cleanup. The
relay revokes its inner Blob URL on `pagehide`; destruction of a frame is not a
guaranteed CPU-stop mechanism.

Default HTML receives no `wasm-unsafe-eval`, including in the creator policy
inherited by Blob documents. Only a host-admitted `HtmlArtifact.webassembly`
enables it in both policies. A module-supplied CSP cannot grant that admission.

## Reproducible browser regression

No website, actual secret, external service, or native bridge is used. A server
bound to `127.0.0.1` provides both the harness and collector. All projected data
is the literal `FAKE_LOCAL_SENTINEL`. Chrome uses a fresh temporary profile and
CDP pipes, without a listening debugging port. The Rust fixture generator calls
`sandbox_artifact`, the same typed production entry point as the actual mount.
The host sets `HtmlArtifact.webassembly` for the exact bytes it admitted; this is
not a module-controlled flag or a new capability grant.

```sh
CARGO_TARGET_DIR=/tmp/this-html-sandbox-target \
  node crates/this-ui/scripts/test-html-sandbox.mjs
```

Requires installed Chrome/Chromium (`CHROME_BIN` overrides the executable), Node
22+, Rust 1.100.0 and cached dependencies: the generator builds with
`--offline --locked`. This does not install dependencies or a browser.

The test first removes the relay and **requires** real collector requests from
auto-navigation and refresh. It then requires zero collector requests with the
relay, while retaining the data/intention/reply/height bridge, rejecting an
unrelated window, removing the mounted frame, and denying default WASM. It also
probes fetch, beacon, resources, a form, a nested frame, WebSocket and navigation
through a newly created Blob. An explicit positive profile admits the synthetic
artifact and requires `WebAssembly.compile` to return a real `WebAssembly.Module`,
then requires both `new WebAssembly.Instance(module)` and
`WebAssembly.instantiate(bytes)` to execute the synthetic `answer()` export and
return 42. Data/intention/reply/height must still work and network navigation remain
blocked. The negative control must fail:

```sh
THIS_HTML_RELAY_MUTATION=direct CARGO_TARGET_DIR=/tmp/this-html-sandbox-target \
  node crates/this-ui/scripts/test-html-sandbox.mjs
```

Measured on 2026-12-03 with **Chrome/158.0.8127.91**: direct mutation produced
one collector request for `location` and one for refresh. The relay produced
zero for all seven protected cases (bridge, host-admitted WASM, location, replace,
refresh, resources, Blob navigation); the bridge, unrelated-window rejection, teardown check and
default WASM denial passed. All ten resource probes reported that they were
attempted; the replacement Blob reported that its script ran. The explicit
`THIS_HTML_RELAY_MUTATION=direct` run failed on one unexpected collector request,
as required. For the same synthetic artifact, the default profile reported
`wasm_blocked:true, wasm_compiled:false`; explicit host admission reported
`wasm_blocked:false, wasm_compiled:true`, with the two-way bridge intact and zero
collector requests even when that admitted page attempted network navigation.
The native `this-ui` suite passed 201 tests; the WASM target passed `cargo check`.
These are Chrome results, not WebKit/Tauri results.

## Actual macOS WKWebView qualification — partial, strict gate red

This separate driver uses the system **WKWebView**, not Playwright WebKit. It
reuses the same synthetic HTML and exact Rust production generator as Chrome.
It creates its own hidden window and `WKWebsiteDataStore.nonPersistent()`, never
opens a user application, and uses only the loopback harness/collector and fake
sentinel. An isolated `.defaultClient` observation handler records native
`WKFrameInfo.request.url`, `securityOrigin`, `isMainFrame`, DOM CSP meta tags, and
policy-violation events. It has no command dispatcher, Tauri key, device API, or
native permission. Its JavaScript frame-depth label is diagnostic data, not an
authorization decision.

```sh
CARGO_TARGET_DIR=/tmp/this-html-sandbox-target \
  node crates/this-ui/scripts/test-html-sandbox-wkwebview.mjs

# Collect all cases despite a qualification failure; STILL exits nonzero.
CARGO_TARGET_DIR=/tmp/this-html-sandbox-target \
  node crates/this-ui/scripts/test-html-sandbox-wkwebview.mjs --observe

# Mutation must additionally report real unexpected collector requests.
THIS_HTML_RELAY_MUTATION=direct CARGO_TARGET_DIR=/tmp/this-html-sandbox-target \
  node crates/this-ui/scripts/test-html-sandbox-wkwebview.mjs --observe
```

Requires macOS, installed Xcode command-line tools (`xcrun swiftc`, AppKit,
WebKit), Node 22+, and the same cached Rust dependencies. Each owned probe process
has a 12-second native watchdog on a separate queue and a 15-second parent
deadline. Neither deadline is a resource quota for a production module.

Measured on 2026-12-03, **macOS 26.5.2 (25F84), WKWebView
21624.2.5.11.8**. The exact same module bytes export `answer() = 42`:

| Profile | Compile | Instance + export | Instantiate bytes + export | Collector |
| --- | --- | --- | --- | --- |
| Default, direct location / refresh controls | Allowed | CSP refused | CSP refused | 1 each |
| Default, relay (bridge / location / refresh) | Allowed | CSP refused | CSP refused | 0 each |
| Host-admitted WASM, relay + location | Allowed | 42 | 42 | 0 |

**The strict test deliberately fails on this engine:** default
`WebAssembly.compile` is not refused. This is not evidence that default WASM
execution succeeds: both independent instantiation/export probes were refused
with a CSP `CompileError` naming `script-src 'unsafe-inline'`. No production
policy, admission flag, or WebAssembly API is changed to turn this result green.
The observation mode retains this failed requirement and exits 1 after the full
matrix. It must not be reported as a fully qualified WASM boundary.

The relay's auto-navigation and refresh attempts emitted enforced `frame-src`
violations in the relay and made zero collector requests. The two-way
data/intention/reply/height bridge and denial of parent DOM access passed. Native
frame observations were: host `http://127.0.0.1:PORT/harness`, HTTP loopback
security origin, main frame; relay `blob:http://127.0.0.1:PORT/UUID`, empty
security-origin protocol/host, not main; module `blob:null/UUID`, likewise empty
origin and not main. These are native frame measurements, **not an invocation
through the actual Tauri/Wry transport**.

A separate probe starts a **finite 1500 ms JavaScript loop**. Native
`stopLoading()` was called between its recorded start and end, and the loop still
completed all 1500 ms. Thus `stopLoading()` did not preempt that execution. No
unbounded loop or pressure test was run, and removal, WebContent termination,
memory, GPU, and message-flood behavior remain unqualified.

## What this does not establish

| Boundary | Qualification |
| --- | --- |
| Browser egress/navigation and relay | Exact Chrome cases above; actual macOS WKWebView location/refresh/bridge cases above only. No universal engine guarantee. |
| Default WASM | Chrome compilation and execution refused; tested WKWebView compilation allowed but instantiation/execution refused. Strict WK compilation gate remains red. |
| Tauri/Wry IPC, iOS | Not qualified by these fixtures. Native command authorization must be enforced independently in the backend. |
| CPU, memory, GPU, WebGL, message floods | No hard resource quota or guaranteed stop is provided by this relay. |
| Every browser side channel, redirects, DNS/private network range | Not an exhaustive network or side-channel qualification. The collector covers loopback requests only. |
| User consent and business effects | Existing host controls remain necessary; this fixture does not authorize or execute them. |

Do not treat this patch as permission to project confidential data into arbitrary
generated HTML or to enable unqualified native capabilities. Such a profile must
remain unavailable or use an inert document fallback until its host-specific
boundaries and stop behavior are qualified.
