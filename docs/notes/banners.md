# Every banner (for the recovery-kit decision)

Chain: only the first matching banner shows in the main chain; the recovery-kit
banner is a separate slot and can stack with it.

Desktop (`Shell.svelte`):
1. Removed from library (risk)
2. Recovery phrase replaced on another device (risk, dismissable)
3. A device joined the library (risk, dismissable)
4. Update available (info, dismissable)
5. Google/iCloud import did not finish (info)
6. Backup safety (warn/risk, `safety.ts`: at-risk / only-one-device / checking)
7. Recovery kit not confirmed (accent, separate slot, dismissable)

Phone (`MobileShell.svelte`):
1. Gallery deletions held (warn, two choices)
2. Removed from library (risk)
3. Backup safety (warn/risk, with progress + keep-awake)
4. Camera-roll backup off (info)
5. Recovery kit not confirmed (accent, separate slot)

Timeline (`Library.svelte`): "Getting your photos" only while the missing
preview count is actually falling (ETA present); otherwise nothing.

Recovery-kit verdict: with no admins, the kit is the only way back when every
device is lost — keep it, but only as banner 7 above (never a gate).
