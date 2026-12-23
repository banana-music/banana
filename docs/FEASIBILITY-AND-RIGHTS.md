# Banana feasibility and rights

Stage 1 decision | 15 December 2026 | Windows first

Proceed with the fictional Silent Demo once the owner approves development. Keep consumer distribution on hold. On 22 December 2026 the owner decided on a free public release under a condition; the table below records it. A listener's subscription cannot supply the app's developer credentials. No approved delivery method or full-track test result is on record here.

This review sets engineering limits. It grants no release authority. Public terms inform the checks below. The developer's accepted agreement, actual runtime behavior and launch markets still need review.

## What can proceed

| Decision | Scope | Condition |
| --- | --- | --- |
| GO | Stage 2 Silent Demo | Connect `ui/Banana-07.html` to deterministic fake playback in `banana-core`. Use fictional songs, original placeholders, synthetic API responses and pure tests. Label the demo as silent. No Apple requests, live sign-in, protected media, telemetry or updater. |
| Conditional GO | Private local feasibility tests | An independently authorized developer may supply their own valid developer token for the tested origin. First confirm the agreement covers that use, the runtime and signing are permitted, and the test data rules below are in place. Otherwise stay in demo mode. |
| HOLD | Ordinary subscriber builds, including free installers, pilot downloads and third-party stores | Require a documented official credential path, rights for the exact package, full-track proof, T1 and T3 through T5, privacy checks and owner release approval. Each store needs its own review. |
| HOLD | Bundled or bootstrap tokens, signed public token files, shared fork credentials, project token minting and hosted brokers | Excluded from this design. Reopening any option requires explicit permission and a fresh security review. Signing a public file leaves its contents readable. |
| Owner exception, 21 December 2026 | The developer token of Apple's web player | Apple gave no permission for this. The owner accepts that Apple may block it at any time. It departs from the row above and from the origin rule under Credentials and isolation. The owner has since turned the Apple gates on in the main app; this records the owner's decision, not Apple's permission. |
| Owner exception, 22 December 2026 | The equalizer for Apple Music songs | Apple gave no permission for this. Its developer agreement says that apps may not modify MusicKit content, and the MusicKit checklist below asks for documented permission first. The owner accepts that Apple may object or block Banana. Banana shows a notice once, before the first Apple Music song the equalizer would change, and keeps it off until the listener chooses to use it. This records the owner's decision, not Apple's permission. |
| Owner decision, 22 December 2026 | A free public release of the Windows installer | The owner decided to release Banana to the public for free and without a paid code-signing certificate. His condition is that everything is tested first and that he has done his own final pass on the exact build. This departs from the row on ordinary subscriber builds above. It records the owner's decision. It is not a legal conclusion, and the rights questions in this document stay open. |
| HOLD | Lyrics, artwork caches, synchronized visuals, social artwork, Last.fm and ListenBrainz scrobbling | Keep disabled through the release checks. Each feature also needs separate rights and data review. Successful playback alone clears none of them. On 21 Dec 2026 the owner allowed one exception: Banana shows lyrics already in the listener's own files. The owner also allowed lookups on LRCLIB that the listener turns on; they are off by default and kept in memory only. LRCLIB's API documentation does not say that publishers licensed the lyrics, so the rights are not cleared. |

## Before Stage 3

The owner should record who accepted which Apple agreement, its date and the clauses covering the proposed Windows client, origin, sign-in flow, testing and distribution. Resolve ambiguity before connecting live accounts. Document permission for the chosen protected playback runtime and any component download. Review the test notice, recipients, retention and deletion procedure before collecting real data.

A private test can establish feasibility with the developer's own credentials. For an ordinary subscriber build, document how the official app obtains, renews and revokes access without asking the listener to become a developer. Until that question is resolved, keep live work within the authorized test scope. If temporary library indexing lacks permission, use permitted on-demand searches and drop local search speed claims.

## MusicKit checklist

Use [Apple's Developer Program License Agreement, D. MusicKit and F. Apple Music Feed API](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/) alongside the applicable Apple Music Identity Guidelines. The implementation choices below include stricter project limits.

- [ ] Limit MusicKit use to helping subscribers access Apple Music. Use Apple's authorization flow. Check subscription eligibility and storefront before enabling live playback. Explain missing access without collecting Apple passwords or verification codes.
- [ ] Enable Play only on a path proven capable of full songs. Require a deliberate listener action to start. Signing in, opening a result and reconnecting must leave audio stopped. Verify Play, Pause and Skip work as labeled. Test every other control shown.
- [ ] Keep access free. No ad placements, paid unlocks, sponsorships, personal information in exchange for access or extra Banana account. Review any proposed funding separately.
- [ ] Load standalone MusicKit JS directly from Apple's documented source in the isolated player. Never bundle, combine, mirror, rehost or precache it for offline use. Check packaged files, service workers and network origins. On load failure show a retry option.
- [ ] Let MusicKit render protected content. No extraction, uploads, downloads, modification or synchronization with other material without documented permission. Keep artwork and descriptive text within permitted playback or playlist management. Explain exactly how favorites and playlists support the requested function. Avoid unrelated profiling, promotional reuse and persistent copies. The equalizer is the owner's exception of 22 December 2026 to the rule on modification. It filters the sound on its way to the speakers. Nothing is extracted, decrypted, saved or uploaded, and no other source is mixed in.
- [ ] Leave previews off. Require separate permission for the source and screen, explicit selection, clear labeling, actual duration and required attribution before enabling any preview. Never silently fall back to a sample. Feed previews have separate promotional limits. They require the relevant promotion screen, adjacent linked Apple Music badge and Apple's specified credit. Stream only, with no saving, caching, video synchronization, unrelated advertising or standalone entertainment use. Feed terms do not authorize a sample player.

## Credentials and isolation

| Credential | Purpose | Lifetime and handling |
| --- | --- | --- |
| Developer Token | Identifies the authorized developer's app. Covers eligible catalog requests. | Check issuer, expected app configuration, issue time, expiry and clock skew. Apple's upper bound for expiry is 15,777,000 seconds from current server time. Honor any earlier expiry. Stop affected calls and request a replacement from the authorized source. |
| Music User Token | Authorizes personalized requests for the listener, alongside developer authorization. | Let MusicKit manage it where supported. Treat its validity independently. On confirmed expiry or revocation, pause account requests and ask the listener to authorize again. Never infer a six-month listener session. |
| Private signing key | Signs developer tokens outside Banana. | Never accept the key in the app or ship it to contributors. The authorized developer retains it outside the project. |

Apple recommends the web token's origin claim. Banana requires an exact match for the tested web origin, including scheme, host and effective port. Verify the real request origin and callback. Reject missing or mismatched origins on this path. Review native Rust requests separately. Never forge an origin or relax certificate checks. A custom scheme or loopback callback needs documented support before use.

The owner's exception of 21 December 2026 breaks the origin rule on purpose. The helper reads the web player's developer token from music.apple.com and sends `Origin: https://music.apple.com` with the hidden player's requests to Apple's API and licence hosts, because Apple refuses the token without it. The token belongs to Apple and was issued for its own site. Apple can withdraw it, change where it is found or refuse the requests, and may treat this use as a breach of its terms. Banana then falls back to the developer token the owner stored, if there is one, and artist logos, banners and motion videos may go missing. The token is kept in memory only, and no token is part of the source, the builds or the logs. See [apple-music.md](apple-music.md#the-developer-token).

Keep credentials out of source, build jobs, continuous integration, fixtures, command lines, logs, crash dumps, diagnostics and settings exports. Use the OS credential store for any permitted app-managed persistence. If unavailable, warn the listener, “Credentials will stay in memory. You'll need to reconnect after quitting.” Never fall back to a plaintext file.

Isolate the local interface and the player by WebView2 profile, with no Node runtime. The interface profile uses its own data directory under `%LOCALAPPDATA%\Banana\WebView2\ui` and runs incognito in the demo, and the player gets a separate profile. The interface loads from a local-only custom scheme under a strict CSP, with navigation locked to that origin and no remote code. Restrict the player to approved destinations and narrowly validated messages. Give it no shell or filesystem access. Test cancellation, stale responses and account switches. Restore a queue after reauthorization only if the same account and live core session are confirmed. Require a fresh Play action.

Sources include Apple's [developer token rules](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens) and [MusicKit user authentication](https://developer.apple.com/documentation/applemusicapi/user-authentication-for-musickit).

## Brazil and listener data

This inventory specifies the intended design. No live traffic or storage audit has run. Before live use, compare it with actual destinations, fields, browser storage and vendor settings using an authorized test profile. Record field names and purposes without copying tokens, personal responses or media.

| Data and purpose | Where it goes | Retention and deletion |
| --- | --- | --- |
| Queue, source, picks, history, local likes, Undo, shuffle, repeat and position | Rust memory in `banana-core`. Send only the current playback window and necessary commands to the player. | A player restart can recover from the surviving core. Quit or core exit loses session state. Sign-out or account change clears it immediately. Closing to tray keeps the session alive. |
| Search text, temporary results and permitted library index | Local interface and `banana-store` memory. Local filtering stays on device. Keep only non-account preferences on disk. | Clear on Quit, sign-out and account change. Cancel pending work and discard late replies. No persistent library database, saved track IDs or artwork files. Offer a local preference reset. |
| Authorization and player session | Apple handles sign-in. Isolate cookies, web storage and any permitted OS credential entries by account. | Quit clears memory. Only approved secure restoration data may survive. Sign-out or account change must end the player session and remove account credentials, browser data and temporary files. Test with a second account and after restart. |
| MusicKit JS, playback and protected media | The device contacts Apple directly for script loading, authorization, playback and media. Expect network address, origin, identifiers and playback activity. Check runtime vendors separately for component and license traffic. | Verify exact recipients and retention. Explain provider controls. Local deletion cannot erase records held independently by Apple or another provider. |
| Apple Music API | `banana-api` sends Apple the applicable authorization, storefront, remote query, item IDs and pagination details. Personalized calls include user authorization. Library results return to the device. | Keep permitted results in session memory only. Do not proxy queries through Banana servers or record request headers and URLs. |
| Hosting, downloads and updates | Hosts may receive IP address, time, requested path, client details and version. No persistent installation ID. | Before enabling, identify each host, country, access policy, log expiry and backup deletion schedule. Disable optional logs. Hold services with undocumented retention. |
| Optional support report | Default off. Show a redacted preview and require opt-in for each submission to a named recipient. Allow only build, OS family, error category and test step. | Exclude tokens, paths, URLs, account IDs, searches, titles and raw dumps. Discard cancelled reports. Set a deletion deadline and request route before enabling uploads. |

No third-party analytics, tracking pixels or automatic crash uploads. Apple's [web player notice](https://www.apple.com/legal/privacy/data/en/apple-music-web/) describes identifiers even when signed out. Review [Apple Music privacy](https://www.apple.com/legal/privacy/data/en/apple-music/) too. Neither notice establishes the exact behavior of this desktop build.

### LGPD decisions to record

Apply Brazil's [Law 13,709](https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2018/lei/l13709.htm) to each operation in scope. These are review questions and proposed controls. No legal basis or transfer mechanism has been approved.

| Article | What the project owner must establish |
| --- | --- |
| 3. Scope | Check processing in Brazil, services aimed at people there, processing of their data and collection while a person is there. Any applicable trigger warrants review, including statutory exceptions. Identify who decides each purpose and who acts on instructions. Include hosting and support providers. |
| 7. Legal basis | Document a basis per purpose and controller. Consider contract necessity only where a relevant agreement exists and the operation is necessary. Assess legitimate interests for minimal security logs against necessity, safeguards and individual rights. For optional reports, evaluate specific, informed, revocable consent. Apple sign-in cannot stand in for that choice. Review sensitive data separately if it arises. |
| 9. Transparency | Before connection, provide an accessible Portuguese notice naming the controller and contact, purposes, methods, duration, recipients, sharing purposes, responsibilities and rights. Explain optional choices, consequences of refusal, tray behavior and what survives Quit. |
| 18. Rights | Provide a free private request channel and local controls. Support confirmation, access, correction, applicable portability, sharing details, consent information and withdrawal, and objections where applicable. Handle anonymization, blocking or deletion of excessive, unnecessary or unlawful data. Erase consent-based data on request subject to Article 16 exceptions. Explain complaints to the ANPD. |
| 33. International transfers | Map each sender, recipient, role, destination and onward flow. Distinguish direct international collection from transfers between processing agents. For each regulated transfer document an applicable mechanism, such as a relevant adequacy decision or valid contractual safeguards, alongside the processing basis. Suspend unresolved flows. |

Under [ANPD Resolution 19/2024, articles 5 and 6](https://www.gov.br/anpd/pt-br/acesso-a-informacao/institucional/atos-normativos/regulamentacoes_anpd/resolucao-cd-anpd-no-19-de-23-de-agosto-de-2024), direct international collection can still fall under the LGPD. Check who actually collects the data before classifying Apple's requests or overseas hosting.

For local erasure, provide Sign out and Clear local data. Verify the queue, index, player partition and account entries are gone after relaunch. Keep Apple library deletion outside this action. For remote records, publish a working private contact before collection. Verify identity proportionately, locate any records with processors, act within applicable deadlines, notify relevant recipients where required and explain any lawful retention. Direct Apple-account requests to [Apple's privacy portal](https://privacy.apple.com/). Test the whole process with synthetic records before inviting listeners.

## Playback evidence required

All tests remain open. For each candidate use new and returning profiles. Play a recording at least three minutes long to its natural end and verify automatic advance. Repeat while inserting, moving and removing upcoming tracks. Check the actual recording and continuity in the background. Log build, OS, storefront, subscription status, expected result and observation without user identifiers, credentials or media. A successful login or short preview fails this standard.

| Test | Evidence needed to pass |
| --- | --- |
| T1. Windows | Test Evergreen WebView2 with the key system MusicKit JS selects (PlayReady expected, Widevine only if offered). Cover clean install, missing Runtime, protected component setup, full tracks, offline and proxy failure, and retry. Qualify only a permitted working path. If it fails, hold Windows live unless a new owner decision authorizes a bundled engine. |
| T3. Authorization | Verify the real origin, Apple sign-in, two-factor flow, cancellation, callback, expiry, clock skew, account isolation and deletion. Reject wrong origins. Distinguish subscription failure from network errors. |
| T4. Queue | Change the next item within five seconds of handoff. Verify actual playback determines the displayed result, handle late rejection, and recover after player failure without duplicating entries. Confirm the interface starts without protected components. |
| T5. System controls | Verify one Windows system player and one action per media key. Exercise tray, focus, sleep, wake, headset and second launch. Remove duplicate handlers. |

Qualify Linux independently under T2, including protected component setup and MPRIS media controls. Defer macOS to T6. A passing Windows build says nothing about either platform.

## Name, licensing and release

- [ ] Treat Banana and Cuefold as uncleared candidates. Before publication, list launch markets and relevant software and service categories. Search exact names, spelling and sound variants, translations and similar logos through [Brazil's INPI](https://www.gov.br/inpi/pt-br/acesso-a-informacao/perguntas-frequentes/marcas), [WIPO](https://branddb.wipo.int/) and national registers in each market. Check existing products, stores and public use. Record dates, owners, status, overlap and the reviewer's decision. Rename if neither clears.
- [ ] Use original artwork and interface assets. Avoid bitten-fruit imagery, Apple logos and implied endorsement. Keep any accurate compatibility reference secondary to the product name. Verify required attribution, badges and wording against [Apple trademark guidance](https://www.apple.com/legal/intellectual-property/guidelinesfor3rdparties.html) and the current Apple Music Identity Guidelines before publication.
- [ ] Apply [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) to original code after confirming ownership and contributor rights. Its patent grant has a defined scope. Include the license, preserve applicable notices, mark modifications and carry forward required NOTICE material. Audit direct and transitive dependencies, fonts, icons, binaries and build outputs for attribution, source and redistribution duties. Resolve conflicts before shipping.
- [ ] Exclude Apple content, MusicKit JS, credentials and third-party runtime rights from Banana's license grant. If P-WV2 uses Widevine, check its download and redistribution terms. For [PlayReady](https://learn.microsoft.com/en-us/playready/overview/license-to-use-playready), establish whether platform coverage applies or separate licensing is required before development on that path.
- [ ] Separate OS code signing and Ed25519 update verification. Isolate private keys from routine builds. Pin dependencies and build actions, scan releases, verify provenance and signed checksums, reject tampered updates and rehearse key rotation with two maintainers.
- [ ] Review each distribution channel, including direct downloads, package managers and any applicable [App Review rules](https://developer.apple.com/app-store/review/guidelines/#apple-music). Record the package, market, rights evidence, test results, reviewer and date. Return unresolved items to the owner before Stage 4 distribution decisions.

The immediate decision covers fictional work and narrowly authorized feasibility tests. No trademark search result, accepted developer agreement, runtime entitlement, live test pass or legal clearance is claimed.
