<script lang="ts">
  import PageHeader from '../components/PageHeader.svelte';
  import { tabType } from '$lib/tabs/registry';
  import type { Tab } from '$lib/tabs/types';

  /** The empty frame of a tab until its area brings the real view: the tab's title, what it shows, and its kind. */
  let { tab }: { tab: Tab } = $props();
</script>

<PageHeader title={tab.title} sub={tab.key} />
<div class="kind meta">{tabType(tab.kind)?.label}</div>

<style>
  .kind { padding: 18px 24px; }
</style>
