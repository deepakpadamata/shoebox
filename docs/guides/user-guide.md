# Shoebox user guide

*5-minute read. We are open source — feel free to point an AI agent at the
codebase ([github.com/deepakpadamata/shoebox](https://github.com/deepakpadamata/shoebox))
and ask any questions.*

Shoebox keeps your photos on *your* devices and syncs them directly between
them. No account, no server.

**Your devices are your account.** A "library" is the set of devices you join
together. Your devices generate their own anonymous IDs — no sign-up, no
passwords. Any device can add or remove another; there are no admins.

**Keepers hold the originals.** A keeper is a device that keeps every
full-size photo (a computer or small always-on box). Other devices keep
smaller previews and fetch originals when you open them. A photo counts as
backed up when two or more devices hold it, or a keeper does.

## First run

1. **Create a library** on your first device. It picks a sensible role
   (phone = previews, computer = keeper); change it later in *Devices → Role*.
2. **Save the recovery kit.** You get 24 words — the only way back if
   *every* device is lost. Keep them somewhere safe and offline. Day to day,
   you never need them: any surviving device can add a new one.
3. **Add a second device.** On the first device, *Settings → Backup → Add a
   device* and scan the code (or paste it). On the new device, check that
   both screens show **the same six digits** and tap *They match*.
4. **Bring photos in.** On a phone, turn on camera backup — new photos sync
   when on Wi-Fi and charging. On a computer, import a folder (or from
   Google Photos / iCloud via **＋ Import**). Your phone's gallery is read
   where it sits; Shoebox keeps no second copy.

## Sharing an album

Albums are shared with people who have the app. Invite with a QR or text
code (one use, seven days). Photos with a location ask first: keep it or
remove it from the shared copy. Owners can remove someone; everyone else
leaves from the album's settings.

Anyone without the app can still view a shared album with a **web link** —
the link carries a key, the photos are encrypted, and the link can be
revoked any time.

## Searching and People

Search runs on the device you hold: dates, places, text in photos, and who
is in them — indexed once on your devices, searchable offline. *People*
groups faces found on your devices (never sent anywhere): name a group and
its photos are found by that name.

## When something goes wrong

- **Lost a device:** remove it from another device (*Backup → Devices*).
- **Lost every device:** install Shoebox, choose *I lost my devices*, and
  enter the 24 words plus a link from any device that still has the library.
- **"At risk" / "Only on this phone":** open another device, or add a keeper.
- **Help:** *Settings → Help → Create a diagnostics report* — versions and
  counts only, no photos. Nothing is sent.

Your data is yours: *Settings → Export* writes every original to plain
folders. Shoebox collects no analytics and has no accounts.
