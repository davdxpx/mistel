<script lang="ts">
  import type { DisplayPlanReport } from '$lib/studio/types';

  let { report }: { report: DisplayPlanReport } = $props();

  const liveW = $derived(
    Math.max(1, report.ui?.liveWidth || report.resolution.width || 1280),
  );
  const liveH = $derived(
    Math.max(1, report.ui?.liveHeight || report.resolution.height || 720),
  );
  const designW = $derived(
    Math.max(1, report.ui?.designWidth || report.resolution.baseWidth || 1280),
  );
  const designH = $derived(
    Math.max(1, report.ui?.designHeight || report.resolution.baseHeight || 720),
  );

  // Original 16:9 frame scaled onto live canvas coordinates around center
  const origScale = $derived(Math.min(liveW / designW, liveH / designH));
  const origW = $derived(designW * origScale);
  const origH = $derived(designH * origScale);
  const origX = $derived((liveW - origW) / 2);
  const origY = $derived((liveH - origH) / 2);

  // Movie overlay rectangle mapped into live canvas space
  const movieNorm = $derived(report.camera.movie.normalized);
  const movieRect = $derived({
    x: movieNorm.x * liveW,
    y: movieNorm.y * liveH,
    w: movieNorm.w * liveW,
    h: movieNorm.h * liveH,
  });

  function paneColor(role: string, clamped: boolean): string {
    if (clamped) return 'var(--bad)';
    if (role === 'backdrop_cover') return 'var(--leafdk)';
    return 'var(--ink)';
  }

  function paneFill(role: string, clamped: boolean): string {
    if (clamped) return 'var(--badbg)';
    if (role === 'backdrop_cover') return 'var(--okbg)';
    return 'var(--sel)';
  }
</script>

<div class="sfwrap">
  <div class="sfbar">
    <span class="h3">Live viewport preview ({Math.round(liveW)} x {Math.round(liveH)})</span>
    <span class="meta mono">{report.targetSpec} ({report.resolution.strategy})</span>
  </div>

  <div class="sfstage">
    <svg
      class="sfsvg"
      viewBox="0 0 {liveW} {liveH}"
      role="img"
      aria-label="Screen fill layout diagram for {report.targetSpec}"
    >
      <!-- Full live viewport -->
      <rect x="0" y="0" width={liveW} height={liveH} fill="var(--wash)" stroke="var(--rule2)" stroke-width={liveW * 0.003} />

      <!-- Movie fit overlay (when pillarboxed or letterboxed) -->
      {#if report.camera.movie.fitKind !== 'exact_fill'}
        <rect
          x={movieRect.x}
          y={movieRect.y}
          width={movieRect.w}
          height={movieRect.h}
          fill="none"
          stroke="var(--warn)"
          stroke-dasharray="{liveW * 0.01} {liveW * 0.008}"
          stroke-width={liveW * 0.0025}
        />
      {/if}

      <!-- Original 16:9 baseline frame -->
      <rect
        x={origX}
        y={origY}
        width={origW}
        height={origH}
        fill="none"
        stroke="var(--ink3)"
        stroke-dasharray="{liveW * 0.012} {liveW * 0.008}"
        stroke-width={liveW * 0.0025}
      />

      <!-- Safe inset boundary -->
      {#if report.ui}
        <rect
          x={report.ui.safeRect.x}
          y={report.ui.safeRect.y}
          width={report.ui.safeRect.w}
          height={report.ui.safeRect.h}
          fill="none"
          stroke="var(--ok)"
          stroke-dasharray="{liveW * 0.006} {liveW * 0.006}"
          stroke-width={liveW * 0.0025}
        />

        <!-- Original 16:9 ghosts + displacement vectors -->
        {#each report.ui.panes as p (p.id + ':ghost')}
          {@const gx = origX + p.original.x * origScale}
          {@const gy = origY + p.original.y * origScale}
          {@const gw = p.original.w * origScale}
          {@const gh = p.original.h * origScale}
          {@const cx1 = gx + gw / 2}
          {@const cy1 = gy + gh / 2}
          {@const cx2 = p.placed.x + p.placed.w / 2}
          {@const cy2 = p.placed.y + p.placed.h / 2}
          <rect
            x={gx}
            y={gy}
            width={gw}
            height={gh}
            fill="none"
            stroke="var(--rule2)"
            stroke-dasharray="{liveW * 0.005} {liveW * 0.005}"
            stroke-width={liveW * 0.002}
          />
          {#if Math.abs(cx2 - cx1) > 1 || Math.abs(cy2 - cy1) > 1}
            <line
              x1={cx1}
              y1={cy1}
              x2={cx2}
              y2={cy2}
              stroke="var(--ink3)"
              stroke-width={liveW * 0.002}
            />
          {/if}
        {/each}

        <!-- Placed re-anchored panes (backdrops first, HUD foreground above) -->
        {#each report.ui.panes as p (p.id)}
          {@const stroke = paneColor(p.role, p.safeAreaClamped)}
          {@const fill = paneFill(p.role, p.safeAreaClamped)}
          <g>
            <rect
              x={p.placed.x}
              y={p.placed.y}
              width={Math.max(4, p.placed.w)}
              height={Math.max(4, p.placed.h)}
              {fill}
              fill-opacity={p.role === 'backdrop_cover' ? 0.35 : 0.72}
              {stroke}
              stroke-width={liveW * 0.003}
            />
            <text
              x={p.placed.x + Math.max(8, liveW * 0.008)}
              y={p.placed.y + Math.max(18, liveW * 0.018)}
              fill={stroke}
              font-family="var(--monof)"
              font-size={Math.max(16, Math.round(liveW * 0.014))}
              font-weight="600"
            >
              {p.id}
            </text>
          </g>
        {/each}
      {/if}
    </svg>
  </div>

  <div class="legend">
    <span class="leg"><i class="sw" style="border-color: var(--ink); background: var(--sel);"></i>HUD pane</span>
    <span class="leg"><i class="sw" style="border-color: var(--leafdk); background: var(--okbg);"></i>Backdrop cover</span>
    <span class="leg"><i class="sw" style="border-color: var(--bad); background: var(--badbg);"></i>Safe-area clamped</span>
    <span class="leg"><i class="sw dash" style="border-color: var(--ok);"></i>Safe insets rect</span>
    <span class="leg"><i class="sw dash" style="border-color: var(--ink3);"></i>Original 16:9 frame</span>
    {#if report.camera.movie.fitKind !== 'exact_fill'}
      <span class="leg"><i class="sw dash" style="border-color: var(--warn);"></i>Movie {report.camera.movie.fitKind}</span>
    {/if}
  </div>
</div>

<style>
  .sfwrap { display: flex; flex-direction: column; gap: 8px; }
  .sfbar { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
  .sfstage { border: 1px solid var(--rule); border-radius: var(--radius); background: var(--paper); padding: 10px; }
  .sfsvg { display: block; width: 100%; max-height: 280px; height: auto; }
  .legend { display: flex; flex-wrap: wrap; gap: 12px; font-size: 12px; color: var(--ink2); }
  .leg { display: inline-flex; align-items: center; gap: 5px; }
  .sw { width: 11px; height: 11px; border: 1.5px solid var(--ink); border-radius: 2px; display: inline-block; }
  .sw.dash { border-style: dashed; background: transparent; }
</style>
