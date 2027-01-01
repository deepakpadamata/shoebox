<script lang="ts">
  // A face cut out of its photo (S1-19): the app cuts a small square around the face box and
  // keeps it, so a screen of faces never loads whole photos (on a phone often the originals).
  import { blobUrl, type BlobKind, type FaceOut } from '../lib/api';

  let { face, size = 96, round = true }: { face: FaceOut; size?: number; round?: boolean } = $props();
  // A cached cover crop from regroup, when one exists; otherwise cut on demand from the photo.
  const src = $derived(face.cover ? blobUrl(face.cover, 'cover' as BlobKind) : blobUrl(face.photo, `face:${face.rect.map((v) => v.toFixed(4)).join(',')}` as BlobKind));
  const fallback = $derived(blobUrl(face.photo, 'thumb' as BlobKind));
  let shown = $state(0);
  $effect(() => { shown = 0; });
</script>

<span class="crop" class:round style="width:{size}px;height:{size}px">
  <img src={shown ? fallback : src} alt="" loading="lazy" onerror={() => (shown = 1)} />
</span>

<style>
  .crop { position: relative; display: inline-block; overflow: hidden; background: var(--surface-2); flex: none; }
  .crop.round { border-radius: 50%; }
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
</style>
