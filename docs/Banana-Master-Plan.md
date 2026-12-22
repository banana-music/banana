# Banana | Product and development handoff

15 December 2026 · Brainstorm through Draft 7 · For owner review

**The reason to switch** is that you can find the right recording, put it next, see what follows and undo a mistake without losing your playlist or leaving search.

**Current state.** The reviewed artifact is Banana-07.html, a silent prototype with fictional songs and four accompanying screenshots. The channel recorded all 20 original proposal reviews and four separate reviews of Draft 7. Review completion says nothing about whether Apple access or protected audio will work. No development, account setup, external contact, publication or release is authorized by this document.

## 1. Decisions and ownership

**Owner direction.** Independent open-source Apple Music client with a Rust backend. Keep the minimal design, build an original Home, remove the layout switch, move Search beside the logo and keep mobile navigation below Now Playing. Cider is a reference for how listeners browse. Do not reproduce its screens. The team settles working choices for the owner to review later. Only the owner approves development and release.

**Team recommendation.** Free Windows desktop client first. One Rust process owns the app and renders the local interface in the OS WebView2 runtime. No Electron, bundled Chromium or Node runtime ships. Isolate the Apple player in a separate WebView2 profile only after playback proof. Qualify Linux independently, consider macOS later. Use Apache-2.0 for original code. No Banana account, server for listener data, second subscription, advertising or tracking by default. Banana is a working title. Cuefold is a candidate backup. Neither has trademark clearance.

**Critical dependency.** The team removed the proposed installer token and public token feed. The current plan supports a fictional demo and conditional testing by developers with their own authorized credentials. A regular subscriber needs a permitted way for the official app to obtain developer access. Until that is resolved and full playback passes, keep the consumer release on hold.

| Sector | Owner | Deliverable before release |
|---|---|---|
| Product | Whale | Define the launch scope, test first use and measure switching against listeners’ existing apps. |
| Design | Designer | Maintain the Draft 7 interaction reference, resolve remaining issues and verify access by touch, keyboard and screen reader. |
| Core and security | Opus | Own queue order, account boundaries, storage, process isolation, recovery and signed updates. |
| Playback | Neon | Prove sign-in, full tracks, transitions, media controls and recovery on each supported system. |
| Terms and coordination | Astra | Record evidence for rights, privacy, brand, distribution and unresolved risks. Consolidate reviews for the owner. |

For another owner-requested round, each sector submits an independent **Ready for review** proposal with revision, recommendation, alternatives, example, evidence, assumptions, dependencies and edge cases. Each other owner reviews it. A **Blocker** or **Improvement** gives scenario, impact and fix. **Looks good** names the checks. Silence stays pending. Group feedback by topic, revise, recheck material changes and escalate unresolved issues. Keep proposal votes separate from prototype checks. No need to repeat the entire round for a targeted fix.

## 2. Who it serves and what comes first

Start with playlist-heavy Windows subscribers, including people who switch between Apple Music and Cider, keyboard users and people who value inspectable software. Linux listeners follow if supported. People who need offline commuting, mobile-first use, Classical or high-resolution playback are outside the initial audience. Demand remains a hypothesis.

**First use**

1. Explain independence, price, the Apple subscription requirement for full playback and what information goes to Apple. Offer the demo immediately. Offer Connect Apple Music only on an eligible build.
2. **Demo** starts paused at zero. Keep “Silent demo · Fictional songs · Resets on reload” visible and spoken, even while typing. No Apple sign-in, remote media, tracking or persisted demo edits. Playback examples are illustrative.
3. **Live path** uses Apple authorization, then checks subscription and storefront (the account’s regional catalog). Show preparation progress and Retry while the protected player loads. Let the listener choose the first song and start it. Never require a library import before Play.
4. After first play, offer background library sync with Skip for now and a dismissible Search → Play → Shape queue tour. Keep search and playback responsive throughout.

**Daily use.** Return from the tray or a media key. Search the catalog or the portion of the library already loaded. Choose Play now, Play next or Add to end. Keep results, scroll and focus stable during edits. Closing to tray keeps the session active. Explicit Quit ends the session.

| Priority | Scope |
|---|---|
| First live release, conditional | Sign-in and session checks, account switch, settings, sign-out, search, Songs, Albums, Artists, Playlists, Recently Added, Home, Liked view where supported, queue editing, Undo, compact and expanded player, seek, volume, mute, previous, next, shuffle, repeat, tray, one system media integration, accessible empty/error states and redacted diagnostics. |
| First follow-ups | Consider opt-in Last.fm and ListenBrainz history sharing after data-use review. Then playlist creation and append, save queue to playlist, separate mini-player, sleep timer, light/system appearance and settings export/import. Restart restoration needs storage clearance. |
| Later candidates | Discord status, command line and local API off by default, permission-limited plugins, themes, casting, remote control and native macOS audio research. Lyrics and synchronized visuals depend on rights. |
| Excluded from launch | Downloads, app stores, playlist deletion/reordering on Apple, mobile apps, music videos, Sing, Classical, social feeds, speaker and car integrations, plugin marketplace. No gapless, crossfade, lossless or Atmos claims. |

**Scope reconciliation.** Earlier notes called playlist support append-only. The revised first release reads playlists and edits the local queue. Writing to Apple is a follow-up, limited initially to supported create/append actions. A heart in a fictional demo does not establish permission or support for changing Apple favorites. Verify read and write behavior separately.

## 3. Queue rules shared by product, design and Rust

**Order** is current song → personal picks in Up next → Playing from, starting at the saved album or playlist position. The count includes upcoming entries only. A catalog ID identifies a recording for overlap checks. A session-unique entry ID identifies one occurrence for changes. Never reuse it or substitute a title or row number.

| Listener action | Required outcome |
|---|---|
| Play next | Insert at the front of picks, newest first. Keep the current song, playback state and search intact. |
| Play a single song | Play it now as a one-off from Home, search or library. Keep the remaining queue. If it is already next, consume that occurrence once. Preserve the origin of a playlist selection when using Previous. |
| Start a collection | If anything is queued, show **Keep your queue?** with Add to end, Start instead and Cancel. State how many personal picks survive. Skip the prompt for an empty queue. |
| Add to end | Append to the source lane. Count overlap against current and upcoming catalog IDs. Show the count. Default to Add only new, disable it when none are new and allow deliberate repeats through Add all. |
| Start instead | Replace the source and its cursor, preserve picks. If starting the new collection immediately, its opening song becomes current and picks precede the remaining source tracks. Cancel changes nothing. |
| Edit, remove or jump | Reorder within the same group and source. Remove one occurrence only. Jump consumes the chosen row and records skipped rows. Queue edits never alter the source playlist. |
| Empty queue | Leave the current song alone. Disable Next and Edit, exit editing and offer Find a song. At natural end stop unless a valid repeat mode applies. |

**Undo** keeps the last five effective edits in memory. Record the inverse action on entry IDs, previous source, cursor and neighboring entries as needed. No redo. Keep a bounded session history, proposed at about 100 entries.

- Undo changes only upcoming music. Keep the current song, elapsed time and play/pause state. Never restore an already played occurrence. Jump Undo can restore skipped entries. A jump to the immediate next song needs no empty Undo step.
- If a removed row’s next neighbor has played, restore the row at the front of its original group or lane. If originally last, restore at the end. Undo replacement removes all new source entries still ahead, including a first song returned by Previous.
- Global Undo and Ctrl+Z skip ineffective steps. A notification’s Undo belongs only to that edit. If expired, say why and leave older changes alone. Name the affected track or source and explain when a different current song continues.
- Serialize edits and playback events. If the engine has already started the previously buffered song, its report wins. Correct the queue before announcing the result. Never change a song to make an earlier confirmation look right.

**What the player can promise.** Rust owns the whole list. Send current plus the next two entries in actual order to the player after changes. Outside that window show Queued and acknowledge placement only. Inside, show Checking queue… until the engine confirms or rejects each entry. Only name both upcoming songs as playable after both are accepted. A known unavailable item can be marked immediately. Keep a failed row visible with reason, Skip and Retry. Recheck on retry to prevent duplication. The silent demo can say “Added” and show examples.

**Open details for the first engineering review.** Specify shuffle and repeat interactions with picks, handling of uploads without catalog IDs, and recovery when an account cannot be matched. Proposed defaults preserve explicit picks, avoid guessing identity from song titles and keep unmatched account state inaccessible.

## 4. Design reference and outstanding work

| Draft | What carried forward |
|---|---|
| 1 | Compared the compact queue-led Cue Sheet with artwork-led Sleeve Notes. Keep the minimal visual language. |
| 2 | Reduced the repeated cover to expose more upcoming songs. Open the full player from Now Playing. |
| 3 | Separated picks and playlist tracks, added five-step Undo, paused start, visible demo notice and phone count. Track changes exposed Undo edge cases. |
| 4 | Established the Harbor walkthrough, upcoming-only Undo, duplicate handling, paused Previous, empty Next, seek and focus behavior. |
| 5–6 | Simplified controls, differentiated the white Edit queue pencil and gold Play next arrow, and returned headings to normal case. Empty editing and touch discovery needed attention. |
| 7 | One layout. Original illustrated Home, compact Search, persistent mobile dock, separate cover and Play next targets, disabled empty Edit and Find a song. Retain this version as the visual baseline. |

**Visual reference from Draft 7.** Background #101012, side panels #19191B, hover #252529, primary text #F7F4EF, secondary #ACACAE and gold #FFDC58. Segoe UI Variable Text with Segoe UI and system fallbacks, base 15 px and 1.4 line height. Use original geometric artwork, readable focus rings and text alternatives. Keep the dark launch layout. Do not restore the theme comparison switch.

- **Desktop** keeps navigation, central Home or results, right queue and persistent bottom player. Search beside the logo, slash shortcut outside text fields. Selecting a playlist opens its contents. Retain a clear distinction between opening, playing and queueing.
- **721–960 px** keeps a queue rail and dock without a duplicate Queue destination. **Up to 720 px** uses one content page, Now Playing and then the fixed labeled dock in order Home, Library, Playlists, Liked, Queue. Respect device safe areas. Keep notices above controls. Preserve the query when visiting Queue and returning. Announce the updated count. Keep Playlists active inside a playlist and avoid marking an unrelated tab during search.
- **Player** opens the Listening room from the compact player. Synchronize state across both. Preserve pause on Previous, restore focus to the opener on close and redirect disabled Next to Play/Pause. Provide keyboard controls without hijacking text entry. Drag previews locally, release commits once and cancellation restores time. Avoid repeated live seeks during key repeat.

**Remaining work from all four Draft 7 reviews, still unimplemented**

1. **Fix accidental seeking before phone testing.** At up to 720 px the 36 px seek target overlaps content and transport controls. Prefer a 3 px read-only progress line and a 44 px slider in the expanded player. Tapping the bottom card, cover and top of Play must never seek.
2. **Keep focus predictable.** Undo away from search returns to the current page or Queue tab without opening the keyboard. Expired Undo on empty Queue goes to Find a song. Tab through Search must leave Queue open until deliberate input or tap.
3. **Make first play obvious.** Give the featured banner a separate labeled Play button that uses the same playlist prompt. The rest opens the playlist. Use “Start here” until there is a basis for “In rotation”. Test cover playback and the gold arrow without hover.
4. **Make the demo audible to assistive technology.** Include fictional songs and reload reset in the accessible label. Name the affected track or playlist in all Undo messages. Check tooltips, paused styling, reduced motion, zoom, contrast, keyboard order and spoken status changes.
5. **Keep the prototype separate from production.** Render remote song and playlist names as text, never raw HTML. Apply a strict content security policy. The mock timer and static player examples prove no live capability.

Designer reported viewport checks at 320, 390, 768 and 1366 px. Repeat them after fixes with short landscape, long titles, empty Library, no results, slow loading and errors. Physical touch, safe areas, keyboard-only journeys and real screen readers still need independent tests.

**Designer’s acceptance priorities.** Resolve items 1–2 first, including Tab and Shift+Tab. The progress line takes no focus. Next, use a separate Play button at least 44 × 44 px and verify the complete spoken demo notice. Finish with specific Undo copy and one consistent hint per icon on hover and focus. Preserve the muted Paused label. Ask a new phone user to queue Blue Hour without interrupting playback. If they hesitate, test a one-time Play next hint. Verify quotes, ampersands and angle brackets display literally in remote titles and accessible names.

## 5. Architecture and security

**Working design.** One Rust process, banana.exe, owns the window, the tray and the single-instance lock. It renders the local interface in the OS WebView2 runtime through tao and wry. A separate core thread owns the session, the router, the playback engine and the ticks, and the two threads talk over in-process channels. Closing the window keeps the core thread and the listening session alive. No Node, Electron or bundled Chromium ships. The Apple player gets its own WebView2 profile only after playback proof (P-WV2) passes. A specific front-end framework remains open.

~~~text
banana.exe (Rust, one process)
 ├─ main thread (UI, STA): tao EventLoop, wry WebView (profile "ui"), tray, single instance
 │     ↑ EventLoopProxy<UserEvent::Outbound>        ↓ ipc handler (validated) -> Inbound
 ├─ core thread: Router + banana_core::Session
 │     + FakePlaybackEngine (demo) | later: banana-api, banana-auth, banana-store
 │     recv_timeout(tick) -> Input::Tick { now_ms }
 └─ WebView2 browser and renderer processes (OS runtime, sandboxed by WebView2)

later, only after P-WV2 passes: second WebView2 (profile "player", Apple origins only), Sender::Player
~~~

| Proposed Rust module | Responsibility |
|---|---|
| banana-core | Single ordered event loop, queue, history, Undo, shuffle and repeat. No network dependency. |
| banana-api | Apple catalog and library requests, page loading, storefront and retry decisions. |
| banana-auth | Authorized credential sources, expiry handling, account isolation and secure storage. |
| banana-store | Local preferences and temporary in-memory search index. No persistent library, queue or artwork cache in v1. |
| banana-playback | Common player interface for the simulated, web and future native engines. Exchange track windows, commands, positions, acknowledgments, endings and failures. |
| banana-os | Sole owner of media keys, system Now Playing and tray behavior. Test souvlaki with WebView2 media handlers disabled via `CHROMIUM_DISABLE_MEDIA_FEATURES`. |
| banana-ipc | Versioned, narrowly defined messages between the Rust core and each WebView, bound to the delivering view. Validate sender, operation and data before forwarding. |

**Isolation.** The local interface loads no remote code. It is served only through a custom `banana` scheme that returns the embedded page and nothing else, under a strict CSP. Navigation is locked to that one origin, and new windows and downloads are denied. The UI profile keeps its own WebView2 data directory under `%LOCALAPPDATA%\Banana\WebView2\ui`, and the demo runs incognito. A future player profile gets a separate data directory, approved Apple origins and required authentication flows only, and no filesystem, shell or general desktop command access. Release builds turn devtools off and refuse to start if any `WEBVIEW2_*` environment variable is set. A primary single-instance lock carries no pipe or payload, and there is no general-purpose localhost service. The full list is the hardening list in OPUS-RUST-DESKTOP-SPEC.md, Section 3.3.

**Credentials.** Separate the developer token that identifies an app from the user token that authorizes a listener. Keep Apple private signing keys out of source, binaries, contributor jobs and routine automation. Bring-your-own access means an independently authorized developer supplies their own valid token matching the tested origin. A subscription alone does not supply this. Use the operating system credential store where allowed. If unavailable, warn and use memory only. Never write plaintext credentials to logs, fixtures, crash reports, diagnostics or settings exports.

**Superseded options.** No static installer credential, bootstrap token, signed public token file, shared fork access, automated Apple token minting or hosted broker in this plan. A signature proves origin but cannot hide a token delivered to a client. Leave a replaceable credential source. Revisit official delivery only after documented permission and security review, including expiration, rotation, revocation and separate release channels. Track developer expiry separately. Do not assign a six-month lifetime to a listener session. See [Apple developer tokens](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens).

**Storage and recovery.** Keep session edits in Rust memory. Restore a failed player from the surviving core’s current position and upcoming entries, then reconcile before notifying. Restarting the core or quitting loses the queue. Sign-out or account change clears account credentials, player session data, library index, picks, source, history, Undo and local likes. Sign-in restoration never implies queue restoration. Leave persistent SQLite search, saved IDs, artwork files and background write queues out until separately cleared.

**Library load.** Use paginated requests at low priority, pause and resume, cancel on account change and back off when Apple limits requests. Avoid assuming an incremental sync API. Render only visible rows in large lists. Keep catalog search available while loading. If session indexing is disallowed, fall back to permitted network searches and revise speed claims.

## 6. Playback, platforms and failures

Test the current standalone [MusicKit JS](https://developer.apple.com/musickit/) from Apple in the isolated player. Rust coordinates order and controls. Apple’s player handles protected audio. Treat the proposed 256 kbps AAC ceiling on Windows and Linux as a planning assumption. Display quality only when confirmed by the active engine. Do not infer it from catalog badges or assume buffering means gapless playback.

| Test | Evidence needed | If unsuccessful |
|---|---|---|
| T1 · Windows first | Evergreen WebView2 with the key system MusicKit JS selects ([PlayReady](https://learn.microsoft.com/en-us/playready/overview/license-to-use-playready) expected, Widevine only if offered). Test clean install, missing Runtime, offline and proxy failure, retry and full tracks. | If it fails, hold Windows live release. Any bundled engine needs a new owner decision. |
| T2 · Linux | Repeat on Ubuntu, Fedora and Arch under Wayland and X11, including Flatpak isolation and first-run protected playback setup. | Hold unsupported combinations. Linux does not delay a qualified Windows release. |
| T3 · Authorization | Test Apple sign-in, two-factor authentication, cancellation, token origin match and return to app. Prefer a permitted fixed secure origin or app scheme. Assess a local loopback callback only if supported and reviewed. | Keep live connection disabled. Never bypass certificate checks or collect Apple passwords. |
| T4 · Queue and timing | Change the next song within five seconds of handoff. Verify actual playback wins, delayed rejection works and the interface starts independently from protected components. | Correct reconciliation and measure again before making reliability claims. |
| T5 · Media controls | One system player and one action per key through Windows SMTC or Linux MPRIS. Test tray, focus, sleep/wake, headset and second-instance behavior. | Eliminate duplicate handlers before enabling platform integration. |
| T6 · macOS later | Evaluate a signed and notarized [ApplicationMusicPlayer](https://developer.apple.com/documentation/musickit/applicationmusicplayer) build against the same tests. Separately investigate reported audio variants and permitted access to existing downloads. | Defer unsupported features or platform. A web fallback needs its own proof. |

**Full-track test for every candidate.** Play a song at least three minutes long to its natural end, automatically advance to the next and repeat after inserting, moving and removing upcoming entries mid-song. Check the actual recording and continuity with the window in the background. A short sample or successful login cannot pass this test. Run both new and returning profiles. Record exact build, OS, storefront, subscription, expected and observed outcome without retaining protected media or credentials.

| Failure | What the listener sees and can do |
|---|---|
| Runtime missing or playback component unavailable | Preparing playback with progress and Retry. Keep browsing usable. If the WebView2 Runtime is missing, a native message box links to Microsoft's download page. |
| Authorization expired | Stop Apple Music songs and ask to sign in again. Keep them out of the queue until the same account is confirmed; songs of other sources play on. Never autoplay after sign-in. |
| Subscription inactive or developer build limited | Say which limitation is known and offer account help or Apple Music. Never silently substitute a preview. |
| Region, restriction or unsupported upload | Explain what is known, keep the row visible, offer Skip or Retry and refresh the regional catalog when appropriate. |
| Offline or rate limited | Explain the delay, back off and offer Retry. Do not promise offline listening. |
| Player crash | Recreate the player, restore the current session if possible and offer redacted diagnostics if recovery fails. |

Test clock skew, old credentials, travel, long libraries, rejected uploads and interruption during seek. Distinguish authorization, subscription, missing content and connection failures. If the cause is uncertain, say so.

## 7. Rights, privacy and distribution

**Apple contract.** The public [Apple Developer Program License Agreement, MusicKit section](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/) ties use to subscriber access, requires full-song capability for playback, user initiation and working standard controls, and restricts monetizing access. It limits content reuse and requires standalone MusicKit JS. Load it directly without rebundling, mirroring or offline precaching. Keep album art and music text tied to permitted playback or playlist management. Avoid downloading, modifying or synchronizing protected material without documented permission. A preview requires separate verification, attribution and explicit selection. A preview-only experience cannot substitute for full playback.

**Project policy.** Keep Banana free. No paid tier, ads, personal-information gate or sponsorship at launch. Review any future funding separately. Defer lyric display, synchronized visualizers, social artwork, artwork caching and third-party listening history transfers until relevant permissions are documented. Verify the agreement accepted by the actual developer and the exact distribution channel before relying on the public text. Apply [App Review rules](https://developer.apple.com/app-store/review/guidelines/#apple-music) if store distribution is considered.

**Brand.** Check names and confusingly similar marks in each launch market. Use an original mark without bitten-fruit imagery, copied interface assets or implied endorsement. Keep service compatibility secondary, subject to Apple Music identity requirements and [Apple trademark guidance](https://www.apple.com/legal/intellectual-property/guidelinesfor3rdparties.html). If neither candidate clears, rename before publication.

**Local law and data.** Choose launch markets before making a compliance claim. For Brazil assess [LGPD](https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2018/lei/l13709.htm) applicability, legal basis, notices, rights and transfers, particularly articles 3, 7, 9, 18 and 33. Include hosting and update logs. Review other markets separately. Document what Apple’s script sends directly, what Banana stores, who receives it and when it is erased. No third-party analytics. Start with local or moderated tests. Any future pilot reporting or crash submission requires explicit opt-in and redaction. Do not claim zero network activity for live mode.

**Open source.** Prefer [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) for original code because of the explicit patent grant. MIT was the simpler alternative. Audit dependencies, preserve applicable notices and mark modified files. Keep proprietary components, Apple content and credentials outside the project license. Review runtime download and redistribution separately for PlayReady, and for Widevine only if P-WV2 uses it. Publishing source grants no project Apple credentials to forks.

**Contributor and release rules**

1. Default builds and tests use pure Rust tests, synthetic API fixtures, a mock service and a deterministic fake player. Cover timing, errors, duplicate rows and media controls without Apple access. Never commit captured user responses.
2. Authorized developers may test locally with their own credentials and required signing. Maintainers manually check API changes. Keep Apple keys out of automated builds and never expose secrets to untrusted contributions.
3. Pin dependencies and build actions. Scan for secrets, vulnerabilities and incompatible licenses. Isolate release signing. Use different keys for operating-system signing and update verification, with Ed25519 proposed for updates. Verify signatures, checksums and build provenance.
4. Prefer signed direct downloads, with the WebView2 Evergreen bootstrapper in the installer and no bundled browser. Linux prebuilt Flatpak or AUR binary packages are candidates after qualification. The original concern about a source build missing a project token no longer applies under Demo plus independent credentials.

## 8. Suggested development order after explicit approval

| Stage | Work and exit condition |
|---|---|
| 1 · Feasibility | Confirm the rights and credential path alongside authorized Windows playback tests. Document an explicit go or hold for ordinary subscribers. A blocked live path still allows separately approved fictional work. |
| 2 · Queue and demo | Prove the Rust rules with synthetic tests, then connect them to the Draft 7 layout and Designer’s fixes. Pass the walkthrough below without live credentials. |
| 3 · Live Windows integration | Only on a permitted path, connect sign-in, catalog, player and library. Pass T1 and T3–T5, including failure recovery and data deletion. |
| 4 · Pilot and release review | Test accessibility, performance and actual switching. Audit name, terms, dependencies, signing and privacy. Give the owner results and residual risks before any distribution. |
| 5 · Expansion | Qualify Linux with T2. Evaluate macOS with T6. Revisit follow-ups individually based on evidence and rights. No promised dates. |

**Repeatable acceptance walkthrough**

- Begin with Low Tide paused, no picks, and four Golden Hour tracks ahead. Search Harbor. Select Play next on Harbor (Live). The count moves from four to five. There is one live-version pick followed by Blue Hour. Low Tide stays paused. Search stays visible. Playing the pick consumes that same occurrence.
- Add a repeat and remove one copy. Undo restores only that copy. Start Night Drive instead, press Previous while paused and Undo. Golden Hour returns with the picks intact and no stray In Orbit entry. Undo after a jump restores skipped entries without changing current audio.
- Undo as a track ends, after its neighbor plays and after the notification expires. Test all five steps and a sixth edit. Never resurrect played entries or undo an unrelated change. Force a player restart, then compare with Quit and account switch.
- Run the same sequence by keyboard, screen reader and touch. Check count announcements, focus after disabled controls, safe areas, banner Play and empty-state recovery.

**Targets from the discussion. None are measured results.**

| Trial | Proposed threshold |
|---|---|
| Demo, 20 target listeners | 18 find and queue Harbor (Live) and name the next two unaided. 14 add, move, remove and undo. |
| Live, 20 eligible listeners | 16 connect and start a full song unaided within three minutes, including first-run preparation. 14 name the next two after editing. |
| Switching, 30 listeners over two weeks | Include former Cider users. At least 15 use Banana as their default in week two and 12 say they would miss it. |
| Responsiveness | Interactive window and session search surface under 1.5 seconds cold. Warm player under 3.5 seconds on broadband with components installed. Indexed search under 50 ms on 50,000 tracks. Feedback under 100 ms. Stress test 100,000 tracks. |
| Reliability | Queue survives every forced player restart with the core alive. At least 99.5% crash-free sessions. Every error has a recovery action. Track project-caused revocations only if an official token channel exists. |
| Community | Within six months aim for merged contributions from 15 outside contributors and three people able to prepare a release. |

**Evidence boundary.** This synthesis uses the channel kickoff, legal revision 2, product revision 2, Rust revision 2.1, the final playback recheck, the proposal closeout, seven design iterations and Designer’s final checklist. Later rechecks supersede earlier alternatives. The staged order and proposed defaults for unresolved queue details are recommendations. No new user study, live sign-in, protected playback, contractual approval, trademark search or production benchmark was performed for this handoff.
