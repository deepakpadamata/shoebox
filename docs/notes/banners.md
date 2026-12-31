# Every banner

Chain: only the first matching banner shows in the main chain.

Desktop (`Shell.svelte`):
1. Removed from library (risk)
2. Root key rotated on another device (risk, dismissable)
3. A device joined the library (risk, dismissable)
4. Update available (info, dismissable)
5. Google/iCloud import did not finish (info)
6. Backup safety (warn/risk, `safety.ts`: at-risk / only-one-device / checking)

Phone (`MobileShell.svelte`):
1. Gallery deletions held (warn, two choices)
2. Removed from library (risk)
3. Backup safety (warn/risk, with progress + keep-awake)
4. Camera-roll backup off (info)

Timeline (`Library.svelte`): "Getting your photos" only while the missing
preview count is actually falling (ETA present); otherwise nothing.

Root key: stored on every device in the `root-key` setting; no kit, no banner.
