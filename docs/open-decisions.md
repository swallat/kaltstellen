# Open decisions

What the owner still has to confirm or overrule, in one place. Each entry
points at the block in [spec.md](spec.md) (or a design note) where the
reasoning is. Implementation choices made without the owner are marked
`[assumed]` in the spec and listed here.

## Decided by the owner on 2026-12-26

Review of the open decisions before 1.0.0. Each answer settles the
`[assumed]` entries named; the entries below stay as the record of what was
built.

1. **Update signing (UP1)**: the release workflow signs `checksums.txt`
   with minisign (Ed25519); the private key is an Actions secret, the
   public key is compiled into kaltstellen, which checks
   `checksums.txt.minisig` and requires it from the version that adds it.
   Built: keys are listed in `src/update/trusted-keys.txt` (several allowed,
   Ed25519 or SLH-DSA, for a key change), setup in [signing.md](signing.md);
   while no key is listed nothing is required. Error `KS809`.
   Costs nothing. Known limit: whoever can change the workflow or read the
   secret can still publish a signed release, so this guards less against a
   taken-over repository account than an offline key would. Security
   releases made by the maintenance task are signed too. Not built yet; how the client verifies Ed25519 on every supported
   Windows version is still to be settled when it is built.
2. **Signature verdicts (M2 detail 6)**: kept as built. An unknown root
   (`CERT_E_UNTRUSTEDROOT`) and the other "cannot be decided from local
   data" results stay neutral (`signature not verifiable here`), also for
   a self-made certificate; the claimed publisher is never shown.
3. **Automatic triggers (U4)**: kept as built: poll every 5 s, one string
   per program (name or full path), one profile per trigger program
   (`check-config` refuses a program that triggers two).
4. **M5 failure markers**: kept as built: the markers come from the
   running tray over the pipe; no copy in `state.json`; without a tray no
   markers.
5. **M2 drag and drop, shortcuts**: changed. A dropped `.lnk` is no longer
   refused; its target is resolved and then checked like any dropped file
   (`.exe`, fixed local disk, at most 64 per drop). **Not built yet**; the
   target of a shortcut that is missing, not an `.exe` or on a share is
   refused with its own message. The other M2 drop details stay as built.
6. **Profile assistance H1 to H8**: all assumptions confirmed as built,
   including the guessed thresholds of `Heavy` (500 MiB, 5 % CPU, 1 MiB/s)
   and the 1.5 s interval.
7. **Optional helper**: `stop` of an elevated program is a hard `terminate`
   (owner, 2026-12-26). As built the helper ends it at once, without
   waiting for `stop_timeout_s` and without honouring `on_timeout = keep`
   (`end_elevated` in `src/engine.rs`); the wait and `keep` for elevated
   programs described in design-optional-helper.md are not built. Open
   follow-up: change the code to wait and honour `keep`, or change the
   design note. The protected copy in `%ProgramFiles%` and clients
   authenticated by owner and session stay as designed.

Also settled: the licence is `MIT OR Apache-2.0` (both files in the
repository); no code-signing certificate for now (2026-12-26).

## Open

Details chosen while building M2 drag and drop and M5 failure markers,
which the owner asked for on 2026-11-23 (spec section 8):

1. **M5 where the markers come from**: the tray's error state (L9) over the
   pipe (`status` gets the field `last_switch`); no copy in `state.json`.
   Without a running tray, no markers.
2. **M5 when they refresh**: when the page asks for its state (start, the
   window getting the focus again, at most every 2 s) and when a switch
   from the window has ended; the tray re-checks L9 resolution before it
   answers. The window does not wait for a starting tray, waits at most
   0.5 s for a busy pipe and 1 s for the answer (about 1.5 s at worst).
   When the tray does not answer in time, the last known markers stay;
   only an answer replaces them. A switch from the tray menu or a hotkey
   while the window is open but not focused shows up when it gets the
   focus again (no timer).
3. **M5 which entries**: only the profile the last switch made active;
   matched by executable name, and by path where both the error and the
   entry have one (failed starts). Errors without a program, failed
   resumes (`KS106`, programs of the profile left behind) and errors of
   child processes under their own name get no marker.
4. **M5 look**: a red mark with the code and a few words per error
   (`KS110 start failed`), the full error as tooltip, a red edge on the row.
5. **M2 drop target**: anywhere in the window while a profile is shown,
   including the open `Add a program` dialog; nothing during other
   dialogs; at most 64 files per drop; shortcuts (`.lnk`) are refused like
   other non-`.exe` files instead of being resolved (superseded on
   2026-12-26: they are to be resolved); only files on a fixed
   local disk (as for icons), checked before any file access.
6. **M2 navigation**: the page takes every drop, so the WebView never opens
   a dropped file; the existing navigation guard stays as the second line.
7. **M2 status of a drop**: the summary of a drop becomes the host's
   status line (`drop_done`), so it survives a refresh; refusals the page
   shows itself stay until the next action of the user.
8. **L9 path check of a failed start**: a failed start resolves only when a
   process of that name runs from the path it tried (not a same-named
   program from another folder); for that check the image path of processes
   of that name is read with query rights during the re-checks only. Adds a
   detail to the decided L9 rules (spec L9).
9. **M2 local disk**: "fixed local disk" is what Windows reports as fixed,
   so a USB hard disk counts as local; a symbolic link or junction on a
   local disk that points to a share is followed.

Choices made while building "what a program is" (M2, N1, command line),
which the owner asked for on 2026-11-23 with local sources only (spec M2):

1. **Where it is read**: in the window by one background thread, version
   resources of a batch first, then signatures one file after the other;
   the page gets `pending` and a `program_info` event when there is more,
   so the window never waits. On the command line on up to 8 threads.
2. **Size limit**: files over 1 GiB are not hashed for the signature
   (`not checked`); measured about 0.4 s for 238 MiB and 0.5 to 1.5 s for
   369 MiB on the owner's machine.
3. **Cache**: per window, by file, at most 1024 files; when full, the
   finished entries looked up longest ago go (down to 768), entries still
   being read stay. A file is read again when its size or modification
   time changes. The page keeps finished answers only until the state is
   refreshed (focus), another profile is shown or `Add a program` opens,
   so an updated program and the file behind a running name are looked up
   afresh. If the reader thread fails, what it was to read shows as "not
   checked" instead of staying pending; it ends when the window closes.
4. **Which string table**: the tables of `\VarFileInfo\Translation` in
   order, then `040904B0`, `040904E4`, `04090000`, `000004B0`; each field
   from the first table that has it.
5. **Text from files**: control characters, bidirectional marks and
   overrides (also U+061C) and invisible format characters (U+200B to
   U+200D, U+2060 to U+2064, U+FEFF) removed, whitespace collapsed, at
   most 200 characters (also protects the terminal from escape sequences).
6. **Signature check**: an own signature first, then every Windows catalog
   that lists the file's SHA-256 hash, then (only if none does) SHA-1; no
   revocation check, URL retrieval from the local cache only. No network
   access is requested, but that it causes none is not proven: Windows'
   automatic update of its root and disallowed certificate lists has no
   WinTrust flag; manual check 13e verifies it. Three verdicts for a
   signature that is there: valid (publisher shown); **not verifiable
   here** for results that mean "cannot be decided from local data"
   (`CERT_E_UNTRUSTEDROOT`, `CERT_E_CHAINING`,
   `CRYPT_E_NO_REVOCATION_CHECK`, `CRYPT_E_REVOCATION_OFFLINE`,
   `CRYPT_E_SECURITY_SETTINGS`, whose text says that a local security
   setting blocks the check), shown neutrally, since offline or unknown
   roots are no sign of tampering. The trade-off: a program signed with a
   self-made certificate (its own root, `CERT_E_UNTRUSTEDROOT`), as an
   impostor would use, is also shown neutrally as "not verifiable here"
   rather than as a warning; its claimed publisher is never shown, and the
   company it names appears as unverified text. **Not valid** for everything
   else (changed file, expired, revoked, distrusted, test certificate,
   unknown errors). "No signature" only when `WinVerifyTrust` and the
   last error both say so (Microsoft's sample).
7. **What is shown**: the description (else the product) and the
   publisher only for a valid signature; the company the file names only
   where no valid signature names a publisher; `unsigned` and `signature
   not verifiable here` in italics and muted, `⚠ signature not valid` in
   the warning colour; everything in a tooltip. Nothing while the file is
   unknown.
8. **Command line**: `kaltstellen list` stays as it was (fast, nothing
   read); `kaltstellen list --info` and `kaltstellen status --unassigned`
   (a short list, where what a program is matters) add two spaces after
   what each line had before, then `<description>, signed by
   <publisher>`, `<description> (<company>), unsigned`, `signature not
   valid: <reason>` or `signature cannot be verified from local data:
   <reason>`; nothing when nothing is known. `list --info` takes about 0.1
   to 3.5 s on the owner's machine instead of under 0.1 s.

Choices made while building the automatic triggers (U4) on the owner's
request on 2026-11-23, which
[design-automatic-triggers.md](design-automatic-triggers.md) does not
cover. Each is marked `[assumed]` in spec L12 or C9:

1. **Poll interval 5 s** (L12): one poll measured about 3.5 ms of CPU time
   (not a few hundred microseconds); 3 s would be 0.12 % of one core, above
   Q1 if Q1 is read per core, 5 s is about 0.07 % (3.5 ms / 5 s). Start
   noticed within about 5 s, end 5 to 10 s after it.
2. **Trigger form** (C9): one string per program, a name or a full path
   (`trigger = ["sim.exe", 'D:\Games\sim.exe']`), instead of separate `exe`
   and `path` keys.
3. **One profile per trigger program** (C9): a program that triggers one
   profile cannot trigger another one; `check-config` refuses it.
   `priority` is a 32-bit integer and may stand without triggers.
4. **Any manual switch ends automation's ownership** (L12), also one to the
   trigger's own profile: nothing returns by itself when the trigger ends.
5. **Pause, tray start, cancelled end of session** (L12): pausing ends what
   automation owns; switching it on again, starting the tray and a
   cancelled shutdown treat trigger programs that run as starting, so their
   profile is applied.
   After a cancelled end of session the profile they return to is the one
   active then (usually `neutral`), not the one from before the trigger.
6. **Trigger of the profile that is already active** (L12): changes nothing
   and returns nothing.
7. **Return target gone** (L12): a profile from before the trigger that is
   no longer in the configuration becomes `neutral`.
   The same for `Back to` (menu item or notification click).
8. **Notification and undo** (L12): shown for every automatic switch, the
   return included; none when another request already waits; a failed
   switch says so. The one-click undo of decided detail 1 is kept by the
   menu item `Back to <previous>` at the top of the menu, valid until the
   next request, the next automatic switch or the end of the session. The
   notification click does the same only while it is the only
   notification of the tray on screen (chosen after review: the click does
   not say which notification was clicked, the order of the show, hide and
   timeout messages of stacked notifications is not documented, and with
   Do Not Disturb no notification shows); clicks in the notification
   centre do nothing. The menu item acts only if its way back is still the
   one it showed (a later automatic switch while the menu was open makes
   it do nothing). The count of notifications on screen starts afresh
   after the time Windows shows a notification plus 60 s without an event.
   Known limits: the count can still be off when the shell drops messages,
   and a user who closes the newer of two stacked notifications leaves the
   older one counted as the only one; a notification that stays on screen
   longer than that time (or across sleep) is no longer counted, so its
   click does nothing; the duration is read when the tray starts. The menu
   item is the reliable path.
9. **S5 offer** (L12, L7): an automatic switch does not use up the offer;
   when the profile from before the trigger was `neutral`, the earlier
   offer stays.
10. **Equal priority, same poll** (L12): the earlier profile in the file
    wins.
11. **Configuration re-read by the poll** (L12): a changed file is read at
    each poll; triggers added while no profile had any take effect when the
    tray next reads the file (menu opened, switch ended).
12. **Window layout** (M6 Content): the triggers as a text field, one per
    line, with the priority and `Set`, below the hotkey; a copied profile
    does not take them.
13. **What counts as manual** (L12): `recover` from the command line and
    `Back to` (menu item or notification click) hold automation like menu, hotkey and
    window switches.
14. **A waiting trigger ends a hold** (L12): the start or end of a trigger
    that only waits behind a higher one also counts as a change of the
    trigger situation and ends a manual hold.
15. **Hand-back to the user's own profile** (L12): when a higher trigger
    ends and the profile handed back to is the one from before the first
    trigger, automation no longer owns it; it is applied only if not
    active, and nothing returns from it later.
16. **Changed priorities** (L12): when a changed configuration lets another
    running trigger win, the next poll decides again; a manual hold stays.
17. **Unreadable path triggers** (L12): a process whose image path cannot be
    read is tried at three polls, then it does not count.
18. **C9 details**: hard-protected names are allowed as triggers (only
    looked for); a trigger with a path and an entry with another path of
    the same name do not clash.
19. **Status lines and pipe field** (L12, pipe protocol): wording of the
    `tray: …` lines and the `automation` field of the `status` reply.

Details chosen while moving the settings from the tray menu to the main
window, which the owner decided on 2026-11-23 (spec section 8 "Tray menu:
actions only", section 12):

20. **How the running tray takes a setting over** (L5 "Settings from the
    main window"): new pipe commands `set_automation {paused}` and
    `set_update_mode {mode}` within version 1; the tray applies the setting
    at once and writes `settings.json` itself. Chosen over the tray
    re-reading the file (no watcher, immediate effect). Without a tray the
    caller writes the file; a tray that does not take it (an older tray
    rejects the unknown command with `KS505`, a quitting one with `KS501`,
    or no answer in time: the window waits 3 s for the answer to these
    commands) gets the file written by the caller, exit code 0. Only for an
    older tray (`KS505`) do the window and the command line say that it
    keeps its own setting until it restarts, and the window keeps showing
    the saved value with that note rather than flipping back to the older
    tray's state; for a quitting tray or no answer in time they say that
    the value was saved but the tray did not answer in time. A tray that
    took `set_automation` but could not save it answers with a note
    (`taken over … but not saved`); a `set_update_mode` it could not save
    is refused. In both cases the caller writes nothing. Every edit of
    `settings.json` holds `settings.lock` (no lost updates between tray,
    window and command line) and writes through `settings.json.tmp` under
    that lock (a crash leaves at most that file, overwritten next time).
21. **Two checks when a checking mode is chosen in the window** (UP1): the
    tray checks (its result decides on an automatic install) and the window
    runs its own check so it can show the result; both write `update.json`
    atomically. That is two requests to the GitHub API per choice;
    unauthenticated the API allows 60 per hour per address, and a mode is
    chosen by hand, so this is kept rather than having the window wait for
    the tray's result.
22. **`kaltstellen automation [on|off]`** (L12): shows (from the running
    tray, else from `settings.json`), resumes or pauses automatic switching;
    through the tray like the window. When no profile has triggers it adds
    `note: no profile has triggers yet; automatic switching does nothing
    until one has`.
23. **The switch in the window** (M6 Content): `Automatic switching` in the
    header next to `Start at sign-in`, always shown; while no profile has
    triggers it is disabled, dimmed, with the hint `No profile has triggers
    yet; set them under Triggers of a profile.` (tooltip and screen reader).
24. **`Automatic switching paused`** (L12): a disabled line in the tray
    menu while paused, so the menu still says it, in place of the removed
    check mark. Setting the state the tray already has changes nothing (a
    running trigger is not applied again).
25. **Stale menu IDs** (section 8): the IDs of the removed items are not
    reused; a click on them does nothing (`command N has no meaning` in the
    log).
26. **No release yet vs. a repository that is gone** (UP1 "Source"; the
    owner decided on 2026-11-24 that "no release yet" is "nothing newer"):
    a 404 for `releases/latest` is followed by `GET /releases?per_page=1`.
    A release list (a JSON array, maybe `[]`) means "none yet"; any other answer is `KS802`; a failure keeps the check
    failed (`KS801`), so a mistyped `KALTSTELLEN_UPDATE_URL` or a deleted
    repository does not look like "up to date" forever. That is a second
    request, only while no stable release exists. `update --force` without
    a release is `KS802`; published releases of which none has a version
    tag are `KS802` too, not "none".
27. **Setup details** (spec Q2; the owner decided on 2026-11-24 on an
    Inno Setup per-user setup next to the bare executable, and that
    uninstalling asks about the data, keeping by default):
    - the task "Start kaltstellen when I sign in" is checked by default
      and applies on a first installation only; an upgrade keeps what was
      chosen since. `kaltstellen autostart on|off` now also counts as the
      answer to the tray's one-time question (L8);
    - before copying files the setup closes an open main window (WM_CLOSE
      to its window class) and runs `kaltstellen quit` with the new
      executable; it stops when the window stays open for 15 s or `quit`
      reports exit code 5 (the tray neither answered nor ended). The
      Restart Manager is off, since it would close the tray without
      resuming. A silent upgrade starts the tray again if one ran;
    - uninstalling does the same once the user confirmed it (Inno's step
      `usAppMutexCheck`, before anything is removed; No changes nothing)
      and stops when it fails, so it
      never removes the program under a tray that holds programs frozen;
      then `recover` and `autostart off`, and it removes
      `kaltstellen.old*.exe`, `.new.exe`, `.failed.exe`;
    - the question about the data comes only when a `config.toml` exists
      (otherwise nothing worth keeping); deleting removes the files
      kaltstellen writes (`config.toml*`, `settings.*`, `state.*`,
      `seen.json*`, `update.json*`, `kaltstellen.log*`, `webview2\`) and
      then the folder only if empty; `/REMOVEDATA` deletes without asking;
    - English and German pages; an x86_64 setup also installs on ARM64
      (emulated), the aarch64 setup only there;
    - after a self-update the version in the list of installed apps
      follows, if the entry's `InstallLocation` is the updated folder.
28. **Double-click** (spec Q2): without arguments and with a console of
    its own (`GetConsoleProcessList` = 1: Explorer, a shortcut without
    arguments), `kaltstellen` opens the main window and runs the tray; a
    running tray stays and the window comes to the front. From a terminal,
    or without a console, it prints the help as before.

Everything else the owner has not decided yet is deferred (below).

## Open: profile assistance (owner request 2026-11-24)

The helpers of spec section 8, H1 to H8 (a profile from the current
state, load hints, kinds and suggestions, preview, suggestions from use,
compare, templates, choose by kind). The owner asked for them; everything below is **[assumed]** until
the owner has seen the mock (`profile-assist-mock/mock.html` in the project
files) and, later, the real window.

1. **H5 learning without a watcher** **[decided]** (owner, 2026-11-24: (a),
   compare only at transitions): (a) compare only at
   transitions, using lists the tool reads anyway (recommended); (b) in
   addition one single snapshot about 10 minutes after applying, from a
   one-shot timer in the tray (better data, but a new timer and a softer
   "no watcher"); (c) leave H5 out for now.
2. **H1 meaning of "stopped programs"**: running = programs with a window or
   a notification-area icon; stopped = what kaltstellen holds (state file) and
   programs seen earlier that do not run now (default `Stop` only through
   `Everything as it is now`).
3. **H1 `Keep running`** writes `start` with the image path and no arguments
   (A8: the command line of a process is not read).
4. **H1 update mode** adds missing programs only; existing entries are never
   changed there (N1: an entry is a decision).
5. **H2 network**: no per-program volume without administrator rights; `I/O`
   (files, pipes and sockets together) and `Connections` stand in, and a real
   figure waits for the elevated helper. Thresholds of `Heavy` (500 MiB, 5 %
   CPU, 1 MiB/s) and the 1.5 s interval are guesses.
6. **H3 kinds**: a shipped name list plus version resource and folder; the
   table of suggestions; `Stop` pre-sets `on_timeout = keep` for programs with
   a dialog, unsaved-title or open windows; launchers and editors are `Leave as
   it is`; unknown programs get no suggestion.
7. **H3 window signals**: window titles are read in the host to spot `*` or
   `●` and never leave it; `Dialog open` is a heuristic (disabled owner window
   or dialog-class window).
8. **H4 preview**: one planner shared with the switch, a probe that opens the
   same handles as the switch and closes them (visible to endpoint software),
   no side effects, exit code `1` for predicted problems, no tray menu item.
9. **H5 details** (if answer 1 is (a) or (b)): one observation per activation
   (A at the end of the apply, B before the next switch), none after sign-out;
   `usage.json` with counters of the last 10 activations; a suggestion after 3
   of 5; `Suggestions from use` on by default; `Forget what was learned`;
   `KS305`.
10. **H6 compare**: profile with profile only; `Take over from B` and
    `Remove from A` per row; `kaltstellen compare` exits `0` also when profiles differ (`4` unknown profile, `2` invalid configuration).
11. **H7 templates**: data shipped with the tool, rules by kind only, starting
    set `Focus`, `Gaming`, `Presentation`, `Battery saver`; they open the H1
    dialog pre-filled and write nothing themselves; only running and seen
    programs are matched; no own templates in version 1.
12. **H8 choose by kind**: sets rows once, no remembered rule, no kind
    overrides in version 1.

## Decided: optional background helper (owner, 2026-11-24)

Requested by the owner: an optional background component with administrator
rights, installable later, with a portable version without administrator
rights staying possible; the widest scope (watching, acting on elevated
programs, Windows services) **[decided]**. This replaces the earlier decisions
"no background watcher" and "services and elevation later" for the optional
helper only; the tray and the portable use are unchanged (W6, Q1).
Details are in [design-optional-helper.md](design-optional-helper.md).

Decided by the owner on 2026-11-24:

1. Service account `LocalSystem` with privileges removed.
2. Automatic (delayed) start, so no process start is missed.
3. `watch` is an opt-in key per profile (default off).
4. **No code-signing certificate for now**; one comes when the project is
   better known. The helper therefore ships unsigned. It cannot check the publisher of its clients, SmartScreen and antivirus products may warn
   (R15). Safety rests on the protected copy, the allow lists and the checks.
5. The allow list of elevated programs is changed only from an elevated
   prompt (`kaltstellen helper allow ...`), not from the window.

**[decided]** (confirmed 2026-12-26): the protected copy in `%ProgramFiles%` updated by
`kaltstellen helper install`, clients authenticated by owner and session (not
by path), `stop` of an elevated program is `terminate` (at once as built; see 2026-12-26, item 7).

## Decided by the owner on 2026-11-24

- **N3 Icons of paused programs**: no hiding or greying of foreign
  notification-area icons; the tray menu and the main window list the
  paused programs instead (spec section 8 "N3", limitation R9). The exact
  layout, the new state-file field `frozen_at` and the wording of the hint on
  choosing `suspend` (owner request, 2026-11-24) are **[assumed]** until the
  owner has reviewed them.

## Deferred by the owner on 2026-11-23

Decided to be settled later, at the point named:

1. **L7 session end, wait time**: `WM_QUERYENDSESSION` waits at most 4 s for
   the resume; fixed once VM test T20 has measured a real shutdown.
2. **Elevated helper for services (A5, P8)**: the proposal in
   [design-elevated-helper.md](design-elevated-helper.md) stays a proposal, to be decided in detail later. Superseded for the optional helper by "Decided: optional background helper" above; the helper note now covers services too.
3. **Update signing (UP1)**: integrity by SHA-256 from `checksums.txt` only
   for now. Signing (Authenticode certificate or an own key pair) is decided
   together with the release pipeline. Superseded: decided on 2026-12-26
   (minisign), see "Decided by the owner on 2026-12-26".

## Assumptions confirmed by the owner on 2026-11-23

The author's defaults, confirmed as built:

- **P5 programs started by a profile**: a switch to `neutral` does not stop
  programs that kaltstellen started (confirmed separately the same day).
- **UP1 retry waits**: a version that could not be installed is tried again
  1 day after the first failure, 2 after the second, 4 after the third, 7
  after every later one in a row (the rhythm was left to the author).
- **Automatic trigger details**
  ([design-automatic-triggers.md](design-automatic-triggers.md)): `priority`
  is an integer, default `0`, higher wins; a higher trigger takes over from
  a lower one and hands back to it when it ends; equal priority keeps the
  first; debounce about 5 s; the poll interval within 2 to 5 s is fixed
  when measured.
- **M6 lockdown details**: the Content-Security-Policy, no navigation away
  from the page, no new windows, permission requests denied, script
  dialogs and the status bar off (spec M6 "Hosting and lockdown").
- **Configuration file** as the only source of truth; the window reads and
  writes it.
- **W1**: a program that the target profile also freezes stays frozen
  through the switch.
- **W4**: choosing the active profile again applies it again.
- **L1**: one tray per session with a named mutex; the command line reaches
  it over a pipe only the user may open.
- **Main window**: a separate process, content and layout as built; a
  second start finds the open window by a window property.
- **N1 dismiss**: recorded in `seen.json`.

## Decided by the owner on 2026-11-23

- **L5 pipe**: as built, including no fallback when a running tray does not
  answer (exit code 5).
- **L6 interrupt**: as built: stop after the current program, resume
  everything, `neutral`, exit code 1.
- **L7 session end**: as built, except the 4 s wait (deferred item 1).
- **L8 start at sign-in**: never written without consent; the tray asks once
  on its first start (built after this decision). The question is a message
  box on its own thread; `KALTSTELLEN_AUTOSTART_PROMPT` (`yes`, `no`, `skip`)
  for tests and managed installations.
- **L9 error state**: no manual acknowledging; errors stay until the next
  switch or until their cause disappears by itself (built after this
  decision). Checked again when the menu opens and every 30 s while one
  could still resolve, with the rules per error code in spec L9.
- **L10 hotkeys**: as built: a taken hotkey is listed in the menu, the icon
  does not turn red, it is retried.
- **L11 callers**: a caller whose request equals the running switch is
  protected from that switch's next snapshot on, and what was frozen before
  stays frozen; a `--no-wait` caller is protected only while it still runs.
- **M6 toolkit**: WebView2 directly, plain HTML/CSS/JS without build step,
  native window removed, missing runtime gives a clear message and `KS702`.
- **M6 behaviour**: instant save without Save button and undo, as built; a
  second window brings the open one to the front (built after this
  decision).
- **M6 WebView details and bridge**: origin `https://ui.kaltstellen.invalid/`
  with a 403 for everything else; dev tools only in debug builds; user data
  folder `webview2` in the data directory; window 1040 x 760 at 100 %; the
  review options `--screenshot`, `--view`, `--theme`, `--drive` stay in the
  release executable, hidden from help. The message set of
  [gui-bridge.md](gui-bridge.md); every edit is one request and one save;
  the page gets the whole state with every reply.
- **M2 program icons**: shown at 20 CSS pixels in the three lists; read only
  from files on a fixed local disk (no icons for programs on network drives,
  shares or device paths), from a running process of that name first, else
  from an entry's configured path; at most 96 device pixels; kept while the
  window is open, at most 4 MiB; a grey square of the same size otherwise.
- **N2 unassigned programs**: as built: only running programs, compared by
  executable name.
- **Automatic triggers (U4)**: trigger programs per profile, opt-in, a manual
  choice always wins, built after version 1. All points of
  [design-automatic-triggers.md](design-automatic-triggers.md) decided: a
  notification with `Back to <previous>`; manual wins until the trigger
  situation changes; a 2 to 5 s snapshot poll if it stays within Q1; a
  `priority` per profile for two triggers at once; back to the previous
  profile when the trigger ends, after a debounce; `trigger = [...]` per
  profile, checked against its own profile, a section of its own in the
  window; a remembered switch `Automatic switching` (a tray item at first,
  in the main window since the owner's decision of 2026-11-23 that settings
  are not in the tray menu); after sign-in the
  profile from before the trigger is offered. Planned after version 1;
  built on the owner's request on 2026-11-23, before the release (spec L12,
  C9; the choices made while building are under "Open" above).
- **Updates (UP1)**: network access for the update accepted (non-goal
  reworded); only the tray checks, daily; release layout, development
  builds and package-manager behaviour as built; `kaltstellen.old.exe` kept
  until the next update; after an update the last profile is offered, not
  applied; installing automatically by default with a manual and an off
  mode, and updates shown in the main window (built after this decision).
- **UP1 automatic install timing**: retried when a switch ends with
  `neutral` active and after every later check; logged once per version
  while it waits; a saved `on` reads as `auto`; checked again right before
  the tray quits (`quit_if_idle`); no automatic install while the session
  ends; one install at a time. A version that could not be installed after
  it was verified is **tried again regularly**, not over and over (waits:
  1, 2, 4, then 7 days, confirmed above): the tray's timer tries it when the
  wait ends; on request it can be installed at any time.
- **UP1 in the main window**: a section `Updates` at the bottom of the
  sidebar; the window checks by running `kaltstellen update --check
  --quiet`; choosing a mode that checks starts a check at once; `Install`
  opens the same console window as the tray item.
- **Tray menu without settings** (owner, 2026-11-23): the tray menu keeps
  only actions; `Automatic switching`, `Start at sign-in` and the update
  modes are in the main window (spec section 8). The first-start question
  about start at sign-in stays.
- **Settings view in the main window** (owner request 2026-11-24, mock
  approved): all settings in one place, opened from the foot of the sidebar.
  `[assumed]`: the layout (sections `General`, `Program defaults`,
  `Profiles`, `Updates`, `Files and data`, `About`); `Automatic switching`
  stays in the header as a quick switch next to the new place (the owner
  chose this on 2026-11-24), `Start at sign-in` only in `Settings`; the
  `Updates` box left the sidebar; the four keys of `[settings]` are edited in
  the window for the first time (new bridge request `set_defaults`; the time
  to close is limited to 1 to 300 s in the window, the file accepts more); a
  key that is missing and would get its default stays out of the file;
  `[settings]` is created at the end of the file when it is missing;
  `open_location` and `forget_last_profile` are new requests (the page names
  a target, never a path); `reload_config` (the `Reload` button) reads the configuration file again;
  an inline `settings = { … }` table becomes a `[settings]` section when the
  defaults are saved.
- **GUI polish** (owner request 2026-11-24): the main window's colours follow
  the branding (primary teal `#0A7288` light, `#4CCBE3` dark), a failed entry
  is marked by a tint instead of a stripe, and states, motion and focus
  were refined with the rules of impeccable (design checks only, nothing of it
  ships with kaltstellen).
