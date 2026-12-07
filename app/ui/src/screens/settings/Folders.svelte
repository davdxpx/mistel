<script lang="ts">
  import FolderList from './FolderList.svelte';
  import Head from './Head.svelte';
  import { library } from '$lib/library/store.svelte';
  import { settingsStore as s } from '$lib/settings/store.svelte';

  /** The folders of the library, the dumps and the folder releases go to. */
  const c = $derived(library.config);
</script>

<Head title="Folders" note="The Library scans the cheat folders, the editor, import and port read the code of your games from the dump folders, and Release writes new packs and copies into the folder for releases." />
<FolderList title="Cheat files" about="Folders with .mncf files and .mncp packs" paths={c.folders} empty="No cheat folder yet: the Library has nothing to show."
  add={(p) => s.setFolders((n) => ({ folders: [...n.folders.filter((x) => x !== p), p] }))}
  remove={(i) => { const gone = c.folders[i]; return s.setFolders((n) => ({ folders: n.folders.filter((x) => x !== gone) })); }} />
<FolderList title="Dumps" about="Dumps of your own games, to check each cheat against the code" paths={c.dumpFolders} empty="No dump folder yet: patterns and expect are not checked."
  add={(p) => s.setFolders((n) => ({ dumpFolders: [...n.dumpFolders.filter((x) => x !== p), p] }))}
  remove={(i) => { const gone = c.dumpFolders[i]; return s.setFolders((n) => ({ dumpFolders: n.dumpFolders.filter((x) => x !== gone) })); }} />
<FolderList title="Releases" about="Where new packs and copies of released versions go first" single paths={s.settings.outputFolder ? [s.settings.outputFolder] : []}
  empty="Not set: Release asks for a folder each time."
  add={(p) => void s.patch({ outputFolder: p })} remove={() => void s.patch({ outputFolder: null })} />
