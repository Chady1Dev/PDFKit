<script lang="ts">
  import { ChevronUp, ChevronDown, ChevronLeft, ChevronRight } from "@lucide/svelte";

  export let canvasCursor: string;
  export let anchorX: number;
  export let anchorY: number;
  export let dirUp: boolean;
  export let dirDown: boolean;
  export let dirLeft: boolean;
  export let dirRight: boolean;
  export let onMouseDown: (e: MouseEvent) => void;
  export let onMouseUp: (e: MouseEvent) => void;
</script>

<!-- Global capture overlay to lock cursor style and catch all clicks across the entire window -->
<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
  class="fixed inset-0 z-[9998] select-none"
  style="cursor: {canvasCursor};"
  on:mousedown|stopPropagation|preventDefault={onMouseDown}
  on:mouseup|stopPropagation|preventDefault={onMouseUp}
  on:contextmenu|preventDefault
></div>

<!-- Direction Indicator Compass Widget (Fixed at initial middle-click origin point) -->
<div
  class="pointer-events-none fixed z-[9999] flex h-10 w-10 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border-2 border-indigo-500/80 bg-zinc-900/90 text-white shadow-2xl backdrop-blur-md select-none transition-transform"
  style="left: {anchorX}px; top: {anchorY}px;"
>
  <!-- Top arrow -->
  <ChevronUp
    size={14}
    class="absolute top-0.5 text-zinc-400 transition-all {dirUp ? 'scale-125 text-indigo-400' : 'opacity-40'}"
  />
  <!-- Bottom arrow -->
  <ChevronDown
    size={14}
    class="absolute bottom-0.5 text-zinc-400 transition-all {dirDown ? 'scale-125 text-indigo-400' : 'opacity-40'}"
  />
  <!-- Left arrow -->
  <ChevronLeft
    size={12}
    class="absolute left-0.5 text-zinc-400 transition-all {dirLeft ? 'scale-125 text-indigo-400' : 'opacity-30'}"
  />
  <!-- Right arrow -->
  <ChevronRight
    size={12}
    class="absolute right-0.5 text-zinc-400 transition-all {dirRight ? 'scale-125 text-indigo-400' : 'opacity-30'}"
  />
  <!-- Center pivot dot -->
  <div
    class="h-2 w-2 rounded-full transition-all {dirUp || dirDown || dirLeft || dirRight ? 'bg-indigo-400 scale-90' : 'bg-white shadow-[0_0_8px_rgba(255,255,255,0.8)]'}"
  ></div>
</div>
