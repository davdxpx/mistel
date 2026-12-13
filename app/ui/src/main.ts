import { mount } from 'svelte';
import './styles/fonts.css';
import './styles/tokens.css';
import App from './App.svelte';
import { registerEditorCommands } from './editor/tab';
import { registerConvertCommands } from './convert/commands.svelte';
import { look } from '$lib/look.svelte';
import { registerReleaseCommands } from '$lib/release/commands';
import { settingsStore } from '$lib/settings/store.svelte';
import { registerStudioCommands } from '$lib/studio/commands';
import { studio } from '$lib/studio/store.svelte';
import { registerPortCommands } from './port/tab';
import { openHandedFiles } from '$lib/opened';
import { registerShellCommands } from '$lib/shellCommands';
import { inTauri, status } from '$lib/status.svelte';
import { registerBuiltinTabTypes } from '$lib/tabs/builtin';
import { registerUpdates } from '$lib/updates';
import { workspace } from '$lib/workspace.svelte';

registerBuiltinTabTypes();
registerShellCommands();
registerEditorCommands();
registerConvertCommands();
registerReleaseCommands();
registerStudioCommands();
look.start();
registerPortCommands();
workspace.restore();

if (inTauri) {
  import('@tauri-apps/api/core')
    .then(({ invoke }) => invoke<{ version: string; format: string }>('app_info'))
    .then((info) => {
      status.core = info.version;
      status.format = info.format;
    })
    .catch((e) => console.error('app_info failed', e));
  openHandedFiles().catch((e) => console.error('opened_files failed', e));
  settingsStore.load().catch(() => {});
  studio.loadRecompEnv().catch(() => {});
}
registerUpdates();

export default mount(App, { target: document.getElementById('app')! });
