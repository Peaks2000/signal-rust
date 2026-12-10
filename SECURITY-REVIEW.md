# Security Review: signal-native

This review covers the development snapshot. The delivered source fixes the pairing issue by checking for missing frame bodies and using Signal’s own Rust provisioning cipher for envelope parsing and decryption. The review is a single-reviewer source assessment.

## Scope

Native desktop client and its service adapter at the initial source checkpoint

- Scan mode: repository
- Target kind: directory\_snapshot
- Target ID: target\_sha256\_0043f6d1cc37fdb2426e6b761f714606270b497246c457c4b64fe9fb766b4ee2
- Snapshot digest: codex-security-snapshot/v1:sha256:62ae08a69ae24fb1825693266e5a89265f0afb2090cfe76a6355c7ebc4848db6
- Included paths: .
- Excluded paths: none

Limitations and exclusions:
- Single-reviewer static assessment. Final build changes are checked separately.
- No independently verified live account or third-party dependency audit.
- Excluded Remote Signal services and third-party dependency internals outside the source snapshot: Excluded from review
- Excluded Remote services and dependency internals outside the checkout: Excluded from review

### Scan Summary

| Field | Value |
| --- | --- |
| Scan outcome | completed |
| Reportable findings | 1 |
| Severity mix | low: 1 |
| Confidence mix | high: 1 |
| Validation mode | Source review |

Canonical artifacts: `scan-manifest.json` and `findings.json`. This report is a deterministic projection of those files.

## Threat Model

A single-user GTK4 application opens a passphrase-keyed SQLCipher profile, provisions a Signal linked device, and processes messages and authenticated attachment downloads on a Rust service worker.

### Assets

- Linked-device credentials and private identity keys
- Message plaintext and local encrypted history
- Provisioning WebSocket credentials and pending QR link
- Files selected for upload and saved attachment paths

### Trust Boundaries

- Desktop user input to worker commands
- Untrusted transport and linked-device envelopes to service adapter and libsignal
- Remote message fields to local history, GTK labels, and attachment selection
- Local profile and selected output paths to filesystem

### Security Objectives

- Use official authenticated encryption for provisioning and messaging
- Limit process and storage exposure of secrets and disappearing content
- Reject malformed data without a process panic
- Require user selection for attachment writes and prevent overwrites

### Assumptions

- Single Linux desktop user. Root and other processes acting as that same user are outside the local application isolation boundary.
- Profile is created for this client, with no import of official Desktop data.
- Current assessment is single-reviewer and follows only defensive static analysis.

## Findings

| Finding | Severity | Confidence | Detailed write-up |
| --- | --- | --- | --- |
| [Malformed pairing frames can stop the provisioning worker](#finding-1) | low | high | inline below |

### Confidence Scale

| Label | Meaning |
| --- | --- |
| high | Direct evidence supports the finding with no material unresolved blocker. |
| medium | Evidence supports a plausible issue, but material runtime or reachability proof remains. |
| low | Evidence is incomplete and the item is retained only for explicit follow-up. |

<a id="finding-1"></a>

### [1] Malformed pairing frames can stop the provisioning worker

| Field | Value |
| --- | --- |
| Severity | low |
| Confidence | high |
| Confidence rationale | The optional fields and indexing are directly reachable from the provisioning WebSocket in the reviewed snapshot. No arbitrary remote access to that WebSocket is assumed. |
| Category | input validation |
| CWE | CWE-248 |
| Affected lines | vendor/libsignal-service/src/provisioning/pipe.rs:98, vendor/libsignal-service/src/provisioning/pipe.rs:135, vendor/libsignal-service/src/provisioning/cipher.rs:127-142 |

#### Summary

The reviewed snapshot unwraps optional WebSocket bodies and indexes the decrypted-envelope input before validating its length. If a malformed frame reaches the active Signal provisioning socket, the worker can panic and prevent pairing until the app restarts.

#### Validation

The optional fields and indexing are directly reachable from the provisioning WebSocket in the reviewed snapshot. No arbitrary remote access to that WebSocket is assumed. Validation details were not recorded separately.

#### Dataflow

The canonical finding records the affected path at vendor/libsignal-service/src/provisioning/pipe.rs:98, vendor/libsignal-service/src/provisioning/pipe.rs:135, vendor/libsignal-service/src/provisioning/cipher.rs:127-142, but no expanded source-to-sink narrative was recorded.

#### Reachability

Reachability was not recorded beyond the canonical finding summary and affected locations.

#### Severity

**Low** — The behavior is limited to denial of setup during active provisioning. A frame must be delivered by the provisioning service or by a peer able to submit to the active pairing session.

Additional runtime or deployment evidence could raise or lower this severity.

#### Remediation

Check frame bodies and provisioning addresses and use Signal's libsignal provisioning receiver to validate structure and authenticate ciphertext before treating it as a provisioning message.
