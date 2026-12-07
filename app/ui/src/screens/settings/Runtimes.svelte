<script lang="ts">
  import FolderList from './FolderList.svelte';
  import Head from './Head.svelte';
  import { baseName } from '$lib/library/model';
  import { library } from '$lib/library/store.svelte';
  import { settingsStore as s } from '$lib/settings/store.svelte';

  /** The places the cheats run from, which the Library and Packs copy cheats to. */
  const targets = $derived(library.config.targets);
</script>

<Head title="Runtimes and export" note="Places a runtime reads cheats from: a device's cheats folder, an SD card, a folder on this computer. The Library and Packs copy cheats there and say for each place whether it holds the newest version." />
<FolderList title="Places the cheats run" about="Copies never replace a newer version of the same file" paths={targets.map((t) => t.path)} names={targets.map((t) => t.name)}
  empty="No place yet."
  add={(p) => s.setFolders((n) => ({ targets: [...n.targets.filter((t) => t.path !== p), { name: baseName(p) || p, path: p }] }))}
  remove={(i) => { const gone = targets[i]?.path; return s.setFolders((n) => ({ targets: n.targets.filter((t) => t.path !== gone) })); }} />
<p class="note">A device running Peanuts Native is reached over adb instead, on the Test screen: Settings, Devices.</p>
