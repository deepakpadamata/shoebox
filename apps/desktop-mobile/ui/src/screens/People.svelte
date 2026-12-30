<script lang="ts">
  // People (S1-19): named people first, then unnamed groups of faces. Faces are found and
  // grouped on your own devices; nothing leaves them.
  import { onMount } from 'svelte';
  import { api, type PeopleList, type PersonCard } from '../lib/api';
  import { go } from '../lib/route.svelte';
  import { fail, toast } from '../lib/store.svelte';
  import { plural } from '../lib/format';
  import Icon from '../components/Icon.svelte';
  import FaceCrop from '../components/FaceCrop.svelte';
  import Button from '../components/Button.svelte';

  let list = $state<PeopleList | null>(null);
  async function load() {
    try { list = await api.people(); } catch (e) { fail(e); }
  }
  onMount(load);

</script>

<div class="people">
  {#if list && !list.on}
    <div class="empty">
      <b>People is off</b>
      <span class="muted small">Faces are found and grouped on your own devices and never leave them.</span>
      <Button onclick={async () => { await api.setPeople(true); await load(); }}>Turn on</Button>
    </div>
  {:else if list}
    <p class="small muted intro">Faces are found and grouped on your own devices and never leave them. <button class="link" onclick={async () => { await api.setPeople(false); await load(); }}>Turn off</button></p>
    {#if list.people.length}
      <div class="section">People</div>
      <div class="grid">
        {#each list.people as p (p.id)}
          <div class="card-p">
            <button class="face" aria-label={p.name || 'Unnamed'} onclick={() => go(`person/${p.id}`)} ><FaceCrop face={p.cover} size={84} /></button>
            <b class="small nm">{p.name || 'Unnamed'}{p.me ? ' (me)' : ''}</b>
            <span class="muted small">{plural(p.count, 'photo')}</span>
          </div>
        {/each}
      </div>
    {/if}
    {#if list.groups.length}
      <div class="section">Unnamed people</div>
      <div class="grid">
        {#each list.groups as g (g.id)}
          <div class="card-p">
            <button class="face" aria-label="Unnamed person" onclick={() => go(`person/${g.id}`)} ><FaceCrop face={g.cover} size={84} /></button>
            <span class="muted small">{plural(g.count, 'photo')}</span>
          </div>
        {/each}
      </div>
    {/if}
    {#if list.hidden.length}
      <div class="section">Hidden</div>
      <div class="grid">
        {#each list.hidden as h (h.id)}
          <div class="card-p">
            <button class="face" aria-label={h.name || 'Hidden person'} onclick={() => go(`person/${h.id}`)}><FaceCrop face={h.cover} size={72} /></button>
            <b class="small nm">{h.name || 'Unnamed'}</b>
            <div class="iconrow">
              <button class="ic" aria-label="Unhide" title="Unhide" onclick={async () => { await api.hidePerson(h.id, false); toast('Back in People'); load(); }}><Icon name="check" size={18} /></button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
    {#if !list.people.length && !list.groups.length}
      <div class="empty"><b>No people yet</b><span class="muted small">Faces show up here once a device has looked through your photos.</span></div>
    {/if}
  {/if}
</div>




<style>
  .people { padding: 12px; overflow: auto; height: 100%; overflow-x: hidden; box-sizing: border-box; }
  .intro { margin: 0 0 8px; }
  .section { font-size: var(--t-sm); font-weight: 700; color: var(--ink-3); text-transform: uppercase; letter-spacing: .05em; margin: 16px 0 8px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(104px, 1fr)); gap: 12px; }
  @media (max-width: 720px) { .grid { grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; } .face { max-width: 100%; } }
  .nm { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .iconrow { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0; width: 100%; box-sizing: border-box; }
  .ic { border: 0; background: none; color: var(--ink-2); cursor: pointer; width: 100%; height: 44px; min-width: 0; box-sizing: border-box; display: grid; place-items: center; border-radius: 8px; }
  .ic:hover { background: var(--surface-2); color: var(--ink); }
          .card-p { display: flex; flex-direction: column; align-items: center; gap: 4px; text-align: center; padding: 6px; border-radius: 12px; min-width: 0; box-sizing: border-box; }
  .card-p.sel { outline: 2px solid var(--accent); }
  .face { border: 0; padding: 0; background: none; cursor: pointer; border-radius: 50%; }
  .link { border: 0; background: none; color: var(--accent); cursor: pointer; padding: 0; }
  .bar { display: flex; gap: 8px; align-items: center; margin-bottom: 8px; }
  .empty { display: flex; flex-direction: column; gap: 8px; align-items: center; justify-content: center; padding: 48px 16px; text-align: center; }
  .stack { display: flex; flex-direction: column; gap: 12px; align-items: center; }
  .input { height: 44px; border-radius: 12px; border: 1px solid var(--line); background: var(--surface-2); padding: 0 12px; color: var(--ink); font: inherit; width: 100%; box-sizing: border-box; }
  .input:focus { outline: 2px solid var(--accent); outline-offset: 1px; border-color: var(--accent); }
  .row-flex { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
