// Deep links (docs/notes/deep-links.md): `https://shoebox.dpkp.dev/pair?ticket=…`
// and `shoebox://pair?ticket=…` (and join/search/viewer). The plugin delivers the URL;
// this module routes it: pair/join fill their screens, search and viewer navigate.
import { go } from './route.svelte';
import { searchPath } from './search';

export const pending = $state({ pair: '', join: '', viewer: '' });

export type DeepLink =
  | { kind: 'pair'; ticket: string }
  | { kind: 'join'; invite: string }
  | { kind: 'search'; q: string }
  | { kind: 'viewer'; url: string };

export function parseDeepLink(raw: string): DeepLink | null {
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  const host = u.hostname;
  const path = u.protocol === 'shoebox:' ? u.host : u.pathname.replace(/^\//, '');
  if (host !== 'shoebox.dpkp.dev' && u.protocol !== 'shoebox:') return null;
  const q = (k: string) => u.searchParams.get(k) ?? '';
  switch (path) {
    case 'pair':
      return q('ticket') ? { kind: 'pair', ticket: q('ticket') } : null;
    case 'join':
      return q('invite') ? { kind: 'join', invite: q('invite') } : null;
    case 'search':
      return q('q') ? { kind: 'search', q: q('q') } : null;
    case 'viewer':
      return q('url') ? { kind: 'viewer', url: q('url') } : null;
    default:
      return null;
  }
}

export function handleDeepLink(raw: string) {
  const link = parseDeepLink(raw);
  if (!link) return;
  switch (link.kind) {
    case 'pair':
      pending.pair = link.ticket;
      break;
    case 'join':
      pending.join = link.invite;
      break;
    case 'search':
      go(searchPath(link.q));
      break;
    case 'viewer':
      pending.viewer = link.url;
      go('settings/advanced');
      break;
  }
}

export async function initDeepLinks() {
  try {
    const { onOpenUrl, getCurrent } = await import('@tauri-apps/plugin-deep-link');
    const urls = await getCurrent();
    urls?.forEach(handleDeepLink);
    await onOpenUrl((urls: string[]) => urls.forEach(handleDeepLink));
  } catch {
    // Not in Tauri (browser dev), or no deep-link plugin yet.
  }
}
