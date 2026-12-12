<script lang="ts">
  import type { DisplayPlanReport } from '$lib/studio/types';

  /**
   * The display plan drawn to scale: the live surface, the original 16:9 frame, the safe area, each pane where it sat
   * at 16:9 (ghost) and where it is placed now, with its anchor. With `image` the plan is drawn as lines over a
   * screenshot of the same shape, so a clipped HUD shows at a glance.
   */
  interface Props {
    report: DisplayPlanReport;
    /** A screenshot (data URL) to draw the plan over; panes are then outlines only. */
    image?: string | null;
    /** Where each pane sat at 16:9, with a line to where it is now. */
    ghosts?: boolean;
    /** The pillarbox or letterbox of 16:9 movies. */
    movie?: boolean;
    /** Pane id and anchor on each pane. */
    labels?: boolean;
    /** Largest height in pixels. */
    maxHeight?: number;
  }
  let { report, image = null, ghosts = true, movie = false, labels = true, maxHeight = 340 }: Props = $props();

  const liveW = $derived(Math.max(1, report.ui?.liveWidth || report.resolution.width || 1280));
  const liveH = $derived(Math.max(1, report.ui?.liveHeight || report.resolution.height || 720));
  const designW = $derived(Math.max(1, report.ui?.designWidth || report.resolution.baseWidth || 1280));
  const designH = $derived(Math.max(1, report.ui?.designHeight || report.resolution.baseHeight || 720));
  // The 16:9 design frame inside the live surface (Hor+ pads left and right, Vert+ top and bottom).
  const scale = $derived(Math.min(liveW / designW, liveH / designH));
  const frame = $derived({ w: designW * scale, h: designH * scale, x: (liveW - designW * scale) / 2, y: (liveH - designH * scale) / 2 });
  const u = $derived(liveW / 760);
  const movieRect = $derived.by(() => {
    const n = report.camera.movie.normalized;
    return { x: n.x * liveW, y: n.y * liveH, w: n.w * liveW, h: n.h * liveH };
  });
  // display_plan.rs names a movie that fills the screen `exact`.
  const showMovie = $derived(movie && report.camera.movie.fitKind !== 'exact');
  const panes = $derived((report.ui?.panes ?? []).filter((p) => p.anchor !== 'full_bleed_cover'));
  const backdrops = $derived((report.ui?.panes ?? []).filter((p) => p.anchor === 'full_bleed_cover'));
</script>

<svg
  class="sf"
  viewBox="0 0 {liveW} {liveH}"
  style:max-height="{maxHeight}px"
  role="img"
  aria-label="Screen fill plan for {report.targetSpec}: {report.resolution.width} by {report.resolution.height}"
>
  {#if image}
    <image href={image} x="0" y="0" width={liveW} height={liveH} preserveAspectRatio="none" />
  {:else}
    <rect x="0" y="0" width={liveW} height={liveH} fill="var(--wash)" />
    {#each backdrops as b (b.id)}
      <rect x={b.placed.x} y={b.placed.y} width={b.placed.w} height={b.placed.h} fill="var(--okbg)" opacity="0.6" />
    {/each}
  {/if}

  <!-- the original 16:9 frame -->
  <rect x={frame.x} y={frame.y} width={frame.w} height={frame.h} fill="none" stroke="var(--leafdk)" stroke-width={2 * u} />

  {#if report.ui}
    {@const s = report.ui.safeRect}
    <!-- the insets outside the safe area -->
    <path
      d="M0 0H{liveW}V{liveH}H0Z M{s.x} {s.y}V{s.y + s.h}H{s.x + s.w}V{s.y}Z"
      fill="var(--cell-bad)"
      fill-opacity="0.1"
      fill-rule="evenodd"
    />
    <rect x={s.x} y={s.y} width={s.w} height={s.h} fill="none" stroke="var(--cell-warn)" stroke-width={1.5 * u} stroke-dasharray="{6 * u} {5 * u}" />

    {#if ghosts}
      {#each panes as p (p.id + ':ghost')}
        {@const gx = frame.x + p.original.x * scale}
        {@const gy = frame.y + p.original.y * scale}
        {@const gw = p.original.w * scale}
        {@const gh = p.original.h * scale}
        <rect x={gx} y={gy} width={gw} height={gh} fill="none" stroke="var(--ink3)" stroke-width={1.2 * u} stroke-dasharray="{4 * u} {4 * u}" />
        {#if Math.hypot(gx - p.placed.x, gy - p.placed.y) > 2}
          <line x1={gx + gw / 2} y1={gy + gh / 2} x2={p.placed.x + p.placed.w / 2} y2={p.placed.y + p.placed.h / 2} stroke="var(--ink3)" stroke-width={1.2 * u} stroke-dasharray="{4 * u} {4 * u}" />
        {/if}
      {/each}
    {/if}

    {#each panes as p (p.id)}
      <rect
        x={p.placed.x}
        y={p.placed.y}
        width={Math.max(4, p.placed.w)}
        height={Math.max(4, p.placed.h)}
        fill={image ? 'none' : 'var(--ink)'}
        fill-opacity={image ? 0 : 0.78}
        stroke={p.safeAreaClamped ? 'var(--cell-bad)' : image ? 'var(--leaf)' : 'var(--paper)'}
        stroke-width={(p.safeAreaClamped ? 2.5 : 1.5) * u}
      />
      {#if labels}
        <text x={p.placed.x + 7 * u} y={p.placed.y + 16 * u} class="id" font-size={12 * u} fill={image ? 'var(--leaf)' : 'var(--paper)'}>{p.id}</text>
        <text x={p.placed.x + 7 * u} y={p.placed.y + 30 * u} class="anchor" font-size={11 * u} fill="var(--leaf)">{p.anchor}</text>
      {/if}
    {/each}
  {/if}

  {#if showMovie}
    <rect x="0" y="0" width={liveW} height={liveH} fill="#000000" fill-opacity="0.82" />
    <rect x={movieRect.x} y={movieRect.y} width={movieRect.w} height={movieRect.h} fill="var(--wash)" stroke="var(--ink2)" stroke-width={1.5 * u} />
    <text x={movieRect.x + 12 * u} y={movieRect.y + 24 * u} class="id" font-size={14 * u} fill="var(--ink)">16:9 movie, {report.camera.movie.fitKind}</text>
  {/if}
</svg>

<style>
  .sf { display: block; width: 100%; height: auto; border-radius: 5px; background: #0b0c0a; }
  .id { font-family: var(--monof); font-weight: 600; }
  .anchor { font-family: var(--monof); }
</style>
