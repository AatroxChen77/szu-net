# Changelog

## 2.0.0-beta.11

- Refresh all six desktop pages with light and dark themes, visual status indicators and clearer diagnostic guidance.
- Show verified uptime, monitoring coverage and outages together. Mark short interruptions on the hourly timeline.
- Group activity by date and add search. Preview themes in Settings and show both component versions in About.

## 2.0.0-beta.10

- On Windows the CLI watches the desktop for unexpected nonzero exits. Recovery is bounded and stops for explicit quits, upgrades and rollbacks. A local rotating lifecycle log records exit evidence.
- Preserve attribution of an accepted automatic login through route changes for 30 seconds, requiring an online first recheck on the same physical network.
- Race slow TUN DNS lookups against a live check using a recently verified peer. Cached redirects cannot select a portal.
- Show recent monitoring gaps of at least five minutes and include a per-process memory trend script in the Windows portable archive.

## 2.0.0-beta.9

- Discover previews from the public release feed and stable versions from the latest release redirect. Fall back to the REST API with per-source rate-limit cooldowns.
- Reuse a recently checked target for five minutes and distinguish rate limits from network and package errors. Keep signed installer and rollback checks.

## 2.0.0-beta.8

- Detect virtual DNS answers using the active Windows tunnel and invalidate cached results when the default IPv4 source changes.
- Retry anonymous campus HTTPS on connection failures and reuse the verified path for portal discovery and login. Separate physical, backup and tunnel observations in diagnostics.
- Check daemon health every five seconds and exercise repeated crash recovery in Windows installer tests.

## 2.0.0-beta.7

- Separate coverage, verified uptime, inconclusive checks and confirmed loss. Show a 24-hour timeline, daily durations and the longest online streak.
- Group adjacent failures with observed boundaries and causes. Track verified automatic recovery, daily mean and P95 check times, and per-version comparisons. Export the selected interval as JSON.
- Preserve historical gaps and keep previous releases available for rollback.

## 2.0.0-beta.6

- Keep campus HTTPS reachable during DNS outages on selected 172.31/16 physical links. Recheck failed connectivity within 60 seconds without relaxing authentication cooldowns.
- Verify offline replies carrying the local address against the portal. Distinguish status conflicts, address mismatches and unverified pages in diagnostics.

## 2.0.0-beta.5

- Renew recent probe addresses only after a valid live response. Limit reuse to ten minutes after fresh resolution and retry DNS separately after five seconds.
- Offer signed Windows upgrades directly on Overview. Preview builds check daily by default and respect explicit opt-outs. Manual checks and offline rollback remain available in About.

## 2.0.0-beta.4

- Recognize private Srun IPv4 redirects with matching client addresses, including numbered index pages and desktop/mobile portal variants.
- Check the campus HTTPS origin for a matching local address and access point when session status is unavailable. An unverified redirect is shown separately and never authorizes login.
- Add redacted diagnostics and regression tests for reset connections, conflicting redirects and controller mismatches.

## 2.0.0-beta.3

- Prefer Windows system DNS and its cache when a tunnel owns the default route. Keep the physical adapter for HTTP and HTTPS requests and retain adapter DNS fallback for slow or filtered answers.
- Separate recently verified external probe addresses by tunnel state and test resolver selection and failure handling.

## 2.0.0-beta.2

- Allow slow adapter DNS replies to complete while trying system DNS. Start a backup Internet check after 240 ms under a shared deadline.
- On DNS failure, retry external checks against a recently verified peer on the same link for up to three minutes. Never use this fallback for login. Pause authentication for two minutes on a campus session rate-limit response.
- Report primary, backup and retry results separately in Windows diagnostics without storing addresses or response bodies.

## 2.0.0-beta.1

- Begin Windows stability testing with resumable, time-limited process sampling and redacted network diagnostics.
- Exercise upgrade channel ordering, older configuration defaults and recovery in Windows CI.

## 2.0.0-alpha.11

- Preserve damaged SQLite files and stop automatic monitoring when starting a replacement history.
- Show authentication and route details on the overview, add tray diagnostics and reduce hidden-window polling.

## 2.0.0-alpha.10

- Bound teaching checks to one minute and recheck recovery within 15 seconds.
- Respect DNS TTLs with a short adapter-specific cache. Discard answers after failures, network changes and wake.
- When a tunnel has multiple physical candidates, require unique HTTPS session evidence before selecting one.

## 2.0.0-alpha.9

- Discover teaching access points using the SZU HTTPS portal, validate the client address before login and recognize additional session responses.
- Filter proxy-generated DNS answers, query adapter DNS directly and verify dorm gateway identity with the Windows neighbor table.
- Compare default and physical routes in Diagnostics. Export allowlisted results and optionally restrict teaching sign-in to remembered networks.
- Exercise expired sessions, dynamic access points, challenge mismatches and synthetic login requests on loopback.

## 2.0.0-alpha.8

- Check teaching sessions over HTTPS alongside connectivity probes on Windows. Verify the portal address and zone before using an explicit offline result to request login.
- Recheck unrecognized redirects within one minute in Teaching mode. Record session decisions without account details or URLs.

## 2.0.0-alpha.7

- Prefer adapter-specific DNS for Windows teaching-zone traffic, with a bounded fallback to system DNS.
- Keep connectivity probes and HTTPS portal requests bound to the same source address, independent of the system HTTP proxy.
- Report ambiguous physical adapter selection when a tunnel owns the default route.

## 2.0.0-alpha.6

- Bind Windows teaching-zone probes to the physical adapter when the default route uses a tunnel and only one eligible physical source exists.
- Record why an observed portal did not qualify for automatic sign-in and recheck an inconclusive campus result after five seconds.

## 2.0.0-alpha.5

- Added a release acceptance driver for exercising native update and rollback against published Windows previews.

## 2.0.0-alpha.4

- Updated bundled SQLite and checked integer conversions at the database boundary.
- Added opt-in daily version checks, confirmed signed Windows installation and cached rollback.
- Added a Windows installer lifecycle test with a lower-version NSIS fixture and a distinct test CLI.

## 2.0.0-alpha.3

- Added unsaved edit prompts, timing defaults, keyboard navigation and state-specific troubleshooting.
- Bound new dorm consent to the network shown when opening the confirmation prompt.
- Localized the tray menu, disabled unavailable actions and surfaced command errors.
- Added manual release checks, version mismatch warnings, Windows Edge regression tests and SHA-256 verified portable packaging.

## 2.0.0-alpha.2

- Discard stale work when interfaces change, the clock moves back or the machine resumes.
- Preserve sign-in cooldowns, rejected credentials and temporary pauses across daemon crashes. Display the earliest allowed retry separately from the next probe.
- Recover the Windows daemon from the desktop with bounded restart frequency.
- Added a Windows process recovery test, resource sampler and an installer check for CI.

## 2.0.0-alpha.1

- Introduced the Rust guardian service, command line client and bilingual desktop app with tray controls.
- Added network checks before authentication, bounded retries and a separate opt-in for unencrypted dormitory login.
- Added OS credential storage, paused migration from Python 1.x, local history and redacted diagnostic exports.
- Built Windows x64 preview packages. Campus login, resume, extended operation and other platforms still require validation.
