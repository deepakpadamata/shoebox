# Critical User Journeys

The journeys a release must get right. Everything else is polish. A journey
is **critical** if breaking it loses a photo, loses the library, makes a
device look safe when it isn't, or leaves a new user unable to finish
first-run alone.

Status is as of the 0.1 testers' preview (Jan 2027). Feature IDs are from
`docs/02-features.md`; `✓` = in the app, `◐` = partial, `○` = planned.

## Actors

| Actor | Who | Holds |
|---|---|---|
| **Owner** | The person who made the library | Any device; no admin concept — every device may add or remove devices |
| **Joiner** | A new phone / laptop / keeper | A fresh install, empty library |
| **Member** | Someone invited to one shared album | App + one invitation |
| **Guest** | Someone with a web link, no app | A browser |
| **Keeper operator** | Runs the always-on box | `shoebox-keeper` CLI / daemon |

## At a glance

| # | Journey | Critical because | Status |
|---|---|---|---|
| J1 | Install and create a library | Nothing else exists until this works | ✓ |
| J2 | Join an existing library (app) | The most common way a second device appears | ✓ |
| J3 | Add a keeper | Makes "phone fell in the sea" a non-event | ✓ |
| J4 | Add a device from the keeper | Keeper is often the only device awake | ✓ |
| J5 | Daily phone backup | The default way photos enter the library | ✓ |
| J6 | Desktop import (folder / Takeout / iCloud) | Brings in a decade of photos at once | ◐ |
| J7 | Browse offline, open a photo, fetch its original | The app must feel instant with peers asleep | ✓ |
| J8 | See sync honestly, force and resume it | Users must never trust a badge they can't read | ✓ |
| J9 | Albums: make, fill, rename, delete | Organising is the daily habit | ✓ |
| J10 | Share an album with people who have the app | The family-group promise | ✓ |
| J11 | Share an album with people who don't (web link) | The only cloud-adjacent path | ✓ |
| J12 | Search by fact, place, text, meaning, people | 23k photos are unfindable without it | ✓ |
| J13 | People: name, correct, merge, hide | Faces are a privacy surface, not a toy | ✓ |
| J14 | Delete, restore, purge, free space | Deleting from one device must delete everywhere | ✓ |
| J15 | Manage devices: roles, revoke, re-add | Revocation is the only security boundary | ✓ |
| J16 | Recover from losing a device (or all of them) | The one journey that can't be undone by retrying | ◐ |
| J17 | Upgrade every device | A new build must not orphan the old library | ✓ |
| J18 | Open a deep link | Pairing by tapping, not pasting | ◐ |
| J19 | Export and leave | No lock-in is a founding principle | ✓ |
| J20 | Keeper-only day: status, import, search, alerts | The box has no screen | ✓ |

---

## J1 · Install and create a library

**Actor:** Owner, first device. **Goal:** a named, role-assigned library
that can be joined. **Features:** F1.1–F1.5.

1. Install the build for the platform (Mac `.dmg`, Android `.apk`,
   iOS via Xcode, Linux keeper tarball). First launch generates a device
   identity in the OS keychain/keystore — no sign-up, no password.
2. Onboarding offers **Create a library** (no recovery step: the root key
   is stored per-device in the `root-key` setting).
3. Pick a display name and a role: phone → Companion (previews),
   computer → Keeper (all originals), anything else → Viewer.
   The choice is changeable later in *Devices → Role*.
4. Optionally choose an import source (camera roll / folders) or skip.
   Skipping is a first-class outcome; nothing is imported yet.
5. Land on an empty timeline with the Devices header showing: this
   device only, 0 photos, sync state. An empty library must look
   *empty*, never *broken*.

**Success:** the library ID exists, the root key is stored on this
device only, and J2 can start from here. **Failure that matters:**
importing everything before the user chooses folders (fixed: folder
choice gates the first import, `BackupCard`).

## J2 · Join an existing library (app)

**Actor:** Joiner. **Goal:** the new device shows the whole library,
not an empty one. **Features:** F4.1, pairing grant.

1. On a device already in the library: *Devices → Add a device* (or
   *Settings → Backup → Add a device*), choose the joiner's role.
2. The inviter shows a QR (encoding the deep link
   `https://shoebox.dpkp.dev/pair?ticket=…`) and a six-digit code.
   The joiner scans, or pastes the ticket, or opens the deep link.
3. **Both screens must show the same six digits.** Tap *They match*
   on both. Mismatch = wrong device or a MITM — abort, do not join.
4. Joining is a **single transaction**: the inviter's grant carries
   the device list and the library photo count with the new cert, so
   the joiner immediately sees peers, library size and sync state —
   never a "one device, zero photos" state that looks like a new
   library. The Devices header shows peer count, online count,
   library photo count and `summary.head` sync state.

**Success:** joiner sees all photos (previews first, originals on
demand) and the inviter lists it. **Failure that matters:** joiner
joins an *existing* library and the UI still looks empty because the
grant was empty (the 2026-12-31 bug); or joiner has a library of its
own — joining fails with "this device already has a library" (two
libraries cannot merge).

## J3 · Add a keeper

**Actor:** Keeper operator. **Goal:** an always-on device holding
every original. **Features:** F4.3, F4.6.

1. Install `shoebox-keeper` (release tarball, checksum + minisign
   verified, or `cargo build --release -p keeper`). Put it on the big
   disk, in its own folder — never the disk's top folder, so the
   service waits for the mount instead of starting empty.
2. `shoebox-keeper service install` (systemd user unit / launchd);
   `run --name "Pi in the hall"` for a foreground session.
3. On a joined device: *Devices → Add a device → Keeper*. On the
   keeper: `shoebox-keeper pair <code> --name "Pi in the hall"`.
4. Compare the six digits on both screens; answer *yes* on both.
5. The keeper syncs and downloads every original.
   `shoebox-keeper status` shows photos, originals held, at-risk
   photos, and connected devices with how it reaches them.

**Success:** `status` shows the library, and losing the phone is
no longer an emergency. **Failure that matters:** keeper starts
before its disk mounts and reports an empty library; or `pair`
succeeds but the keeper never gets the grant (same as J2).

## J4 · Add a device from the keeper

**Actor:** Keeper operator. **Goal:** pair a phone/laptop from the
box, since the box is usually the only device awake. **Features:**
F4.1, F4.6.

1. `shoebox-keeper devices add [--role companion|keeper|viewer]`
   prints a pairing string (and a terminal QR encoding the `/pair`
   deep link) plus the six-digit code.
2. On the new device: *Add this device to an existing library*,
   paste / scan, compare the six digits.
3. `shoebox-keeper devices` lists it by name and role.

**Success:** the new device joins and the keeper lists it.
**Failure that matters:** the printed string is a raw ticket instead
of a deep link, or the QR is on the joiner side where it does
nothing. Related: `devices remove <device>`, `devices role <device>
…` — any device may do these; there is no admin.

## J5 · Daily phone backup

**Actor:** Owner on a phone. **Goal:** new photos appear on every
device without thinking. **Features:** F2.1, F2.5, F8.1.

1. *Settings → Backup*: turn on camera backup, **choose folders
   first**. Nothing imports until folders are chosen — toggling
   backup on must not start a full import (the `BackupCard` bug:
   `toggle()`/`startPhotos()` enabled with `scope: all` before the
   folder pick).
2. Sync conditions are the user's: Wi-Fi only, charging only,
   battery threshold. When a condition blocks sync, the UI says
   *why* (battery, metered network, backgrounded) and, on mobile,
   honestly: "open the app to finish syncing".
3. New photos import in the background, thumbnails and previews are
   generated by the importing device (weak devices never re-encode),
   and peers fetch originals on demand.

**Success:** a photo taken on the phone is visible on the keeper
within one sync cycle, with a "1 copy" badge until a second holder
appears. **Failure that matters:** the toggle imports everything
before the folder choice; or a scan runs on the main thread and
freezes the app (fixed: `scanJson`/`readPicked` on `Thread{}`,
light `counts`/`folders`/`ids` scans, Swift `scan(token:mode:)`).

## J6 · Desktop import

**Actor:** Owner on a computer. **Goal:** bring in a folder, or a
Google Takeout / iCloud export. **Features:** F2.2, F2.12.

1. **Watched folder / drag-and-drop:** point the app at a folder;
   new files import as they arrive. Dedupe is by BLAKE3 hash —
   the same bytes on two devices are stored once.
2. **Takeout / iCloud:** on the keeper, `shoebox-keeper import
   /srv/exports/takeout-*.zip`. It shows what it found (photos,
   albums, missing files, space needed) and asks before starting.
   The import runs in the daemon: Ctrl-C only stops watching,
   restart resumes by itself, `import --stop` / `--forget` stop it.
   Files are copied into keeper storage, so the export can be
   deleted afterwards.
3. Imported photos sync like any others, and the library shows
   them in the timeline grouped by day/month/year.

**Success:** the export's albums and dates survive; a re-import of
the same folder adds nothing. **Failure that matters:** importing
without asking first; or an unpacked folder and a zip behaving
differently. (○) RAW+JPEG pairs as one item: not yet (Live Photos
and motion photos are done).

## J7 · Browse offline, open a photo, fetch its original

**Actor:** Owner, any device, peers possibly asleep. **Goal:** the
timeline feels instant; originals arrive on demand. **Features:**
F2.3, F3.1–F3.5.

1. Open the timeline: previews render instantly from local storage;
   the grid groups by day/month/year, pinch changes density.
2. Tap a photo: full-screen viewer, swipe and zoom, preview first,
   upgraded to the original when available. Fetching shows progress
   and **which device it is coming from**.
3. Info panel: date, EXIF/camera, location, size; "Where is this
   stored" lists every holder of original / preview / thumbnail.
   Pin ("Keep original on this device") overrides storage policy.

**Success:** every action works with all peers off; a fetch says
where it comes from. **Failure that matters:** a fetch silently
fails when the holder is asleep, or the viewer shows a thumbnail
where a preview was promised.

## J8 · See sync honestly, force and resume it

**Actor:** Owner. **Goal:** always know what is backed up, and
never be lied to. **Features:** F4.2, F4.4, F4.7, F7.1.

1. Devices list: online/offline, last seen, direct vs relayed,
   storage used. LAN-first (mDNS) discovery, relay as fallback —
   nothing needs opening on the router.
2. Per-photo badge: only at-risk ("1 copy") and syncing items are
   badged; safe photos stay unbadged. The health summary says
   "1,204 photos only on 1 device" with a clear call to action.
3. *Sync now* forces a cycle; an interrupted transfer resumes
   where it stopped (first sync copies everything once).
4. A membership poll (every 15 s while visible) re-runs
   `apply_membership`, so a revoked device sees
   *RemovedFromLibrary* even with no sync events — peers refuse
   its connections and it gets no events.

**Success:** "backed up" always means ≥2 holders, or a keeper
holds it. **Failure that matters:** a badge says safe while only
one device holds the original; or a revoked device still thinks
it is in the library (the old app's bug).

## J9 · Albums: make, fill, rename, delete

**Actor:** Owner. **Goal:** organise without duplicating bytes.
**Features:** F5.1–F5.3.

1. Create an album with the `+` in the Albums header (desktop
   sidebar / mobile header). Albums reference photos by hash —
   no duplication.
2. Add from the grid (multi-select) or from the viewer
   (*Add to album* sheet). Cover and sort order are set per album.
3. Rename, or delete: deletion removes the album everywhere; the
   photos themselves stay in the library (album delete is fully
   supported: store trait, all backends, `AppCore`, UI).
4. Smart albums (videos, screenshots, by device/camera) exist
   where implemented; the sidebar scrolls in its own section,
   album names ellipsize at the sidebar width, and the bottom /
   settings stay in view.

**Success:** an album is a view, not a copy; deleting an album
never deletes a photo. **Failure that matters:** album names
running past the sidebar, or a delete that only hides locally.

## J10 · Share an album with people who have the app

**Actor:** Owner + Members. **Goal:** a trip/kid/event album
everyone can add to, without everyone signing up for a service.
**Features:** F6.1–F6.5, F6.9, F8.3.

1. Share an album: it becomes its own replicated namespace.
   Invite by QR or text code — **one use, seven days** — with a
   permission level: *can view* or *can add*.
2. The member accepts (both online). Adding photos with location
   prompts first: keep or strip it from the shared copy
   (setting: Ask / Always keep / Always strip).
3. Members see the activity feed ("Ana added 12 photos").
   Owners remove members (rotate album keys and re-share with
   the rest); everyone else leaves from the album's settings.
4. A member can *save* a shared photo into their library — just
   a reference to the same hash. The owner's keeper may be set to
   *Keep originals* for the album (off by default: previews only).

**Success:** a member adds a photo and it appears on the owner's
devices; removal actually removes (keys rotate). **Failure that
matters:** a view-only member can add; or removal leaves the old
member able to read.

## J11 · Share an album with people who don't (web link)

**Actor:** Owner + Guests. **Goal:** a browser window on one
album, read-only, no account. **Features:** F6.8, viewer.

1. Create a web link from the share sheet: **Live only**, highest
   quality available, max 90 days. No "keep online" (cloud) option;
   no "allow full-size" toggle — download is `original ?? preview`.
2. The link carries a key; the photos are ciphertext. Live links
   are served by your devices (up to 4 servers). Share on the
   phone, go offline: the Mac serves the same link once it adopts
   it on Refresh / `web serve` (until then, only the phone does).
3. The guest opens `https://shoebox.dpkp.dev/a#…` in any browser:
   one album, sorted by date, read-only. Download one photo, or
   all as a zip. There is no write op: no add, no favourite, no
   delete, no rename.
4. The sharer manages the link in the app: create, update,
   rotate, revoke, refresh. Revoke makes the link dead.

**Success:** a stranger with the link sees exactly that album,
nothing else, and cannot write. **Failure that matters:** the
link serves the site (the `/a` shadowing bug) or a whole-library
view; or a revoked link still opens.

## J12 · Search by fact, place, text, meaning, people

**Actor:** Owner. **Goal:** find a photo in 23k without scrolling.
**Features:** F9.1–F9.7.

1. Facts: dates and ranges ("2019", "last summer", "weekends",
   "Christmas"), videos, screenshots, selfies, favourites,
   cameras, lenses, album names — as removable chips.
2. Places: 70,000-place GeoNames list, resolved on-device from
   GPS — works with every other device off.
3. Text in photos: receipts, signs, documents, screenshots read
   by OCR (PP-OCRv6, on-device, engine versioned so reindexing
   is detectable).
4. Meaning: a picture–text model (SigLIP2) indexed once and
   shared as shards; "dog on a beach" finds dogs on beaches.
   Similar photos from the viewer. Coverage is honest:
   *Settings → Search* and `shoebox-keeper index` say how much
   of the library each kind covers and who is indexing.
5. Indexing is shared between devices that can do it (keeper
   up to half its cores, CUDA EP when the GPU is free, CPU
   fallback otherwise).

**Success:** a query works offline and says how much it covers.
**Failure that matters:** a model change silently reuses old
vectors; or coverage claims 100% while text is at 6%.

## J13 · People: name, correct, merge, hide

**Actor:** Owner. **Goal:** find "all of Ana" without a face
recogniser sending anything anywhere. **Features:** F9.5.

1. Faces are found and grouped on your devices only, never sent.
   Groups with ≥5 faces are "Unnamed people" until named.
2. **Naming a group labels all its faces** (not the top 5) and
   the UI follows the new id. "This is me" lives once on the
   person detail page, never on every card.
3. Correct a face ("not Ana"), merge two people (face + name +
   count in the picker; merge into preserves the target's name,
   unnamed merges take the source's; unnamed groups merge
   straight into named persons), hide (with confirmation), and
   unhide from the Hidden section.
4. The People view itself is clean: faces and names with photo
   counts, no action buttons. All actions live in the Person
   view, titled with the person's name.

**Success:** "Ana and me" is a real query; a merge keeps the
surviving name and lands on the surviving person. **Failure that
matters:** one tap deleting a person by mistake (hide/merge
need confirmation); or a name edit that labels only some faces.

## J14 · Delete, restore, purge, free space

**Actor:** Owner. **Goal:** deleting from one device deletes
everywhere, without losing the safety net. **Features:** F2.6,
F2.8, F3.5, F7.2–F7.4.

1. Delete a photo: it moves to Recently Deleted on **every**
   device for 30 days; the tombstone syncs, blob GC runs on
   purge. Restoring brings it back everywhere.
2. Redundancy target: default 2 copies of every original; a
   keeper holding it counts as backed up.
3. *Free up space*: removes only originals that already meet the
   target on other devices. Pin (J7) overrides the policy for
   one item.
4. Storage breakdown per device shows what each holds.

**Success:** a deleted photo is gone from every timeline after
30 days, and never from a device that still holds the only
copy. **Failure that matters:** purge on one device while
another still shows it live; or free-up removing the last copy.

## J15 · Manage devices: roles, revoke, re-add

**Actor:** Owner (any device). **Goal:** the device list is the
security boundary. **Features:** F4.3, F4.5, F1.4.

1. Change a device's role (Keeper / Companion / Viewer) from the
   Devices screen or `devices role` on the keeper.
2. Revoke a device: signed by the library root key, synced in
   the device list. Revoked certs stay listed forever — a
   revocation record makes the original cert dead, and a device
   presenting any other cert signed by a still-member device is
   accepted only while that member is live.
3. A revoked device sees *RemovedFromLibrary* (membership poll,
   J8) and must re-pair from scratch (J2/J4). Keeper `alerts`
   shows new devices and root rotations until `alerts ack`.

**Success:** a stolen phone can no longer read the library, and
re-adding it needs the six digits again. **Failure that matters:**
a revoked device still syncing; or rotation (re-issuing all
certs, pruning superseded ones) not yet existing.

## J16 · ~~Recover from losing a device (or all of them)~~ — RETIRED (Jan 2027)

Manual restore/recover is not a path: every path needs >0 surviving devices, and
0 survivors ≡ creating a new library. Kept only to record the decision.

## J16 (retired) · Recover from losing a device (or all of them)

**Actor:** Owner. **Goal:** survive a lost phone; understand
what happens when everything is lost. **Features:** F1.4, F4.5.

1. **Lost one device:** remove it from another device
   (*Backup → Devices*). The root key lives on the survivors,
   so role changes and revokes work through any surviving
   device. Re-pair the lost one (J2) once it returns.
2. **Lost every device:** ≡ new library (J1). There is no recovery kit and no
   phrase — the root key is per-device. A new install starts a
   new library; a data-only restore plus the old-fashioned
   pairing gets the photos back but leaves a stale duplicate
   device entry. (○) Backup `restore.key` idea: embed the root
   seed / a derived `HMAC(root, "join")` in the backup manifest
   so a restore can optionally join the group, single-use and
   expiring, rotate the root on first use.
3. Backup is the safety net: export (J19) before you need it.

**Success:** losing one device is a chore, not a disaster;
losing all is understood to be a new library. **Failure that
matters:** a UI still promising a 24-word phrase (the old
user guide) after the kit was removed; or a restore that
joins but keeps a ghost device.

## J17 · Upgrade every device

Tested with the mock keeper: `cargo xtask keeper-fixture` (deterministic root key,
certs, 20 photos, build ID) + a second build — diff initial vs final state.

**Actor:** Owner / keeper operator. **Goal:** a new build must
not orphan the old library. **Features:** release profile,
format markers.

1. Install the new build over the old (Mac drag, Android
   install, iOS, keeper tarball). The app shows a banner when a
   newer version is out (*Settings → About*); the keeper says so
   in `status`. Nothing installs itself.
2. The data directory carries a format marker: a newer keeper
   upgrades older data after copying the small files to
   `backups/`; an older keeper refuses data a newer one wrote.
   Neighbouring versions keep syncing.
3. Models are fetched at runtime (not bundled): the new build
   downloads what it needs, and a model change re-embeds and
   regroups faces automatically.

**Success:** all devices run the new build and still see each
other. **Failure that matters:** an upgrade that resets the
library, or a stale `org.shoebox.desktop` install next to the
new `dev.dpkp.shoebox` one confusing pairing.

## J18 · Open a deep link

**Actor:** Joiner / Member / Owner. **Goal:** tap, don't paste.
**Features:** deep links (site pages + native plugin).

1. Pairing: `shoebox://pair?ticket=…` (or `https://shoebox.dpkp.dev/pair?ticket=…`
   if absolutely necessary) opens
   Onboarding with the ticket pre-filled (J2, J4).
2. Shared-album join: `/join?invite=…` opens Albums → join,
   invitation pre-filled (J10).
3. Open a shared album in-app: `/album#<share-fragment>` opens
   the album inside the app (and downloads originals) instead of
   the web viewer (J11).
4. Plain: `/search?q=…` opens Search with the query (J12);
   `/viewer?url=…` pre-fills *Settings → Advanced → Connection*
   viewer field.

**Success:** a tapped link lands on the right screen with the
value filled in. **Failure that matters:** `/album/<id>` or
`/photo/<id>` (an ID alone carries no capability) or a link
that opens the site instead of the app. (◐) Site pages and
Android intent-filter exist; iOS/macOS routing and the
in-app `/album` open are still landing.

## J19 · Export and leave

**Actor:** Owner. **Goal:** take everything out, in plain
folders. **Features:** F8.5.

1. *Settings → Export* writes every original to plain folders
   (no lock-in). Import is the reverse (J6).
2. Shoebox collects no analytics and has no accounts; a
   diagnostics report (*Settings → Help → Create a diagnostics
   report*) is versions and counts only, nothing sent.

**Success:** the export is a complete, re-importable library.
**Failure that matters:** an export missing originals held only
by a keeper, or a report that includes photos.

## J20 · Keeper-only day: status, import, search, alerts

**Actor:** Keeper operator. **Goal:** run the box from a
terminal. **Features:** F4.6, F9.7, `docs/keeper-cli.md`.

1. `shoebox-keeper status [--json]` — photos, originals held,
   at-risk, connected devices and how it reaches them.
2. `shoebox-keeper import <takeout…>` (J6), `search "<query>"`
   (J12), `index [status|pause|resume|compact]` (J12).
3. `shoebox-keeper alerts` / `alerts ack` — new device, rotated
   root key; `status` shows them first until acked.
4. `shoebox-keeper stop` shuts the daemon down cleanly;
   `service install` restarts it on boot.

**Success:** the box is fully operable without a screen.
**Failure that matters:** a command that needs the app, or a
status that hides an at-risk photo behind a percentage.

---

## The one-day happy path

J1 (create) → J3 (keeper) → J2 (phone) → J5 (camera backup)
→ J9 (album) → J10 (share with family) → J11 (web link for
grandma) → J12/J13 (find "Ana") → J8 (check it's backed up)
→ J14 (delete the blurry ones). If a release breaks any link
in that chain, it is not ready.

## How to use this doc

- **Testing:** each journey maps to a test in `crates/shoebox-testkit`
  (multi-node clusters, partitions, fake clock) and a manual
  pass on Mac + Android + keeper.
- **Release checklist:** tick J1–J20 on real devices before
  tagging. J16 and J18 are the known ◐s.
- **When a journey changes**, update it here first, then the
  user guide — the guide is a summary of these journeys, not
  the source of truth.
