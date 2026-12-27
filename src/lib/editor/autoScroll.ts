/** Middle mouse button auto-scroll in the style of Windows and Acrobat. */
import { get, writable, type Readable } from "svelte/store";

const DEADZONE = 12; // px before movement starts
const HOLD_MS = 250; // a longer press is hold-to-pan and ends on release
const WHEEL_GRACE_MS = 300; // ignores wheel jitter from pressing the button

export interface AutoScrollState {
  active: boolean;
  anchorX: number;
  anchorY: number;
  dirUp: boolean;
  dirDown: boolean;
  dirLeft: boolean;
  dirRight: boolean;
}

const IDLE: AutoScrollState = {
  active: false,
  anchorX: 0,
  anchorY: 0,
  dirUp: false,
  dirDown: false,
  dirLeft: false,
  dirRight: false,
};

function velocity(delta: number, maxSpeed: number): number {
  const abs = Math.abs(delta);
  if (abs <= DEADZONE) return 0;
  return Math.sign(delta) * Math.min(maxSpeed, Math.pow((abs - DEADZONE) / 7, 1.35));
}

function swallow(e: Event) {
  e.preventDefault();
  e.stopPropagation();
  e.stopImmediatePropagation?.();
}

export interface AutoScrollController {
  state: Readable<AutoScrollState>;
  isActive(): boolean;
  stop(): void;
  /** Release handler, also used by the overlay that covers the window while active. */
  handleMouseUp(e: MouseEvent): void;
  /** Installs the window listeners and returns their cleanup. */
  mount(): () => void;
}

export function createAutoScroll(getContainer: () => HTMLElement | null): AutoScrollController {
  const state = writable<AutoScrollState>(IDLE);
  const isActive = () => get(state).active;

  let deltaX = 0;
  let deltaY = 0;
  let rafId: number | null = null;
  let pressedAt = 0;
  let movedFar = false;
  let lastTriggerTime = 0;

  function step() {
    const container = getContainer();
    if (!isActive() || !container) {
      rafId = null;
      return;
    }
    const vy = velocity(deltaY, 50);
    const vx = velocity(deltaX, 35);
    if (vy !== 0) container.scrollTop += vy;
    if (vx !== 0) container.scrollLeft += vx;
    rafId = requestAnimationFrame(step);
  }

  const listeners: [string, (e: any) => void][] = [
    ["mousemove", handleMove],
    ["pointermove", handleMove],
    ["mouseup", handleMouseUp],
    ["pointerup", handleMouseUp],
    ["wheel", handleWheel],
    ["keydown", handleKeyDown],
  ];

  function start(e: MouseEvent) {
    state.set({ ...IDLE, active: true, anchorX: e.clientX, anchorY: e.clientY });
    deltaX = 0;
    deltaY = 0;
    pressedAt = performance.now();
    movedFar = false;

    if (rafId !== null) cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(step);

    for (const [type, fn] of listeners) window.addEventListener(type, fn, { passive: false, capture: true });
  }

  function stop() {
    if (!isActive()) return;
    state.update((s) => ({ ...s, active: false }));
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
    for (const [type, fn] of listeners) window.removeEventListener(type, fn, { capture: true });
  }

  function handleMove(e: MouseEvent) {
    if (!isActive()) return;
    e.preventDefault();
    const { anchorX, anchorY } = get(state);
    deltaX = e.clientX - anchorX;
    deltaY = e.clientY - anchorY;
    state.update((s) => ({
      ...s,
      dirUp: deltaY < -DEADZONE,
      dirDown: deltaY > DEADZONE,
      dirLeft: deltaX < -DEADZONE,
      dirRight: deltaX > DEADZONE,
    }));
    if (Math.hypot(deltaX, deltaY) > DEADZONE) movedFar = true;
  }

  function handleMouseUp(e: MouseEvent) {
    if (!isActive()) return;
    if (e.button === 1) {
      // A quick click keeps scrolling until the next click; hold-to-pan ends here.
      if (!movedFar && performance.now() - pressedAt <= HOLD_MS) return;
    }
    e.preventDefault();
    e.stopPropagation();
    stop();
  }

  function handleWheel() {
    if (performance.now() - pressedAt < WHEEL_GRACE_MS) return;
    stop();
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      stop();
    }
  }

  function handleGlobalDown(e: MouseEvent) {
    if (e.button !== 1) {
      if (isActive() && (e.button === 0 || e.button === 2)) {
        swallow(e);
        stop();
      }
      return;
    }

    const container = getContainer();
    if (!container) return;
    const rect = container.getBoundingClientRect();
    const inViewport =
      e.clientX >= rect.left && e.clientX <= rect.right && e.clientY >= rect.top && e.clientY <= rect.bottom;
    if (!inViewport) return;

    swallow(e);
    // pointerdown and mousedown both arrive for one press.
    const now = performance.now();
    if (now - lastTriggerTime < 100) return;
    lastTriggerTime = now;

    if (isActive()) stop();
    else start(e);
  }

  function preventAuxDefault(e: MouseEvent) {
    if (e.button === 1) e.preventDefault();
  }

  function mount() {
    window.addEventListener("mousedown", handleGlobalDown, { capture: true, passive: false });
    window.addEventListener("pointerdown", handleGlobalDown, { capture: true, passive: false });
    window.addEventListener("auxclick", preventAuxDefault, { capture: true, passive: false });
    return () => {
      stop();
      window.removeEventListener("mousedown", handleGlobalDown, { capture: true });
      window.removeEventListener("pointerdown", handleGlobalDown, { capture: true });
      window.removeEventListener("auxclick", preventAuxDefault, { capture: true });
    };
  }

  return { state, isActive, stop, handleMouseUp, mount };
}
