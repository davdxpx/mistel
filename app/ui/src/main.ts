import { mount } from 'svelte';
import './styles/fonts.css';
import './styles/tokens.css';
import App from './App.svelte';
import { registerEditorCommands } from './editor/tab';
import { registerConvertCommands } from './convert/commands.svelte';
import { registerShellCommands } from '$lib/shellCommands';
import { inTauri, status } from '$lib/status.svelte';
import { registerBuiltinTabTypes } from '$lib/tabs/builtin';
import { workspace } from '$lib/workspace.svelte';

registerBuiltinTabTypes();
registerShellCommands();
registerEditorCommands();
registerConvertCommands();
workspace.restore();

if (inTauri) {
  import('@tauri-apps/api/core')
    .then(({ invoke }) => invoke<{ version: string; format: string }>('app_info'))
    .then((info) => {
      status.core = info.version;
      status.format = info.format;
    })
    .catch((e) => console.error('app_info failed', e));
}

export default mount(App, { target: document.getElementById('app')! });
