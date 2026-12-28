import { createEffect, createSignal, onCleanup, onMount } from "solid-js";

export interface SparklineCanvasProps {
  speeds: number[];
  width?: number;
  height?: number;
}

export function SparklineCanvas(props: SparklineCanvasProps) {
  let canvasRef: HTMLCanvasElement | undefined;
  const [hoverIdx, setHoverIdx] = createSignal<number | null>(null);
  const [themeTick, setThemeTick] = createSignal(0);

  onMount(() => {
    if (typeof MutationObserver === "undefined" || typeof document === "undefined") return;
    const mo = new MutationObserver(() => setThemeTick((t) => t + 1));
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    onCleanup(() => mo.disconnect());
  });

  createEffect(() => {
    void themeTick();
    const canvas = canvasRef;
    if (!canvas) return;
    const w = props.width ?? 220;
    const h = props.height ?? 32;
    const dpr = Math.max(1, Math.min(2, window.devicePixelRatio || 1));
    const targetW = w * dpr;
    const targetH = h * dpr;
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const styles = getComputedStyle(document.documentElement);
    const accent =
      styles.getPropertyValue("--accent-primary").trim() ||
      styles.getPropertyValue("--accent").trim() ||
      "#e06d38";
    const muted = styles.getPropertyValue("--text-muted").trim() || styles.getPropertyValue("--muted").trim() || "#71717a";

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const speeds = props.speeds;
    if (speeds.length < 2) {
      ctx.strokeStyle = muted;
      ctx.globalAlpha = 0.35;
      ctx.beginPath();
      ctx.moveTo(0, h - 2);
      ctx.lineTo(w, h - 2);
      ctx.stroke();
      ctx.globalAlpha = 1;
      return;
    }

    const maxSpeed = Math.max(1, ...speeds);
    const step = w / Math.max(1, speeds.length - 1);

    ctx.beginPath();
    ctx.moveTo(0, h);
    for (let i = 0; i < speeds.length; i++) {
      const y = h - 3 - ((speeds[i] ?? 0) / maxSpeed) * (h - 7);
      ctx.lineTo(i * step, y);
    }
    ctx.lineTo(w, h);
    ctx.closePath();
    ctx.fillStyle = accent;
    ctx.globalAlpha = 0.16;
    ctx.fill();
    ctx.globalAlpha = 1;

    ctx.beginPath();
    for (let i = 0; i < speeds.length; i++) {
      const y = h - 3 - ((speeds[i] ?? 0) / maxSpeed) * (h - 7);
      if (i === 0) ctx.moveTo(0, y);
      else ctx.lineTo(i * step, y);
    }
    ctx.strokeStyle = accent;
    ctx.lineWidth = 1.5;
    ctx.stroke();

    const hi = hoverIdx();
    if (hi !== null && hi >= 0 && hi < speeds.length) {
      const x = hi * step;
      ctx.strokeStyle = muted;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, h);
      ctx.stroke();
    }
  });

  return (
    <canvas
      ref={canvasRef}
      style={{ width: `${props.width ?? 220}px`, height: `${props.height ?? 32}px`, display: "block" }}
      onPointerMove={(e) => {
        const rect = e.currentTarget.getBoundingClientRect();
        const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
        setHoverIdx(Math.round(ratio * Math.max(0, props.speeds.length - 1)));
      }}
      onPointerLeave={() => setHoverIdx(null)}
    />
  );
}
