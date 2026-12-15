"use client";
import { useEffect, useRef, useState } from "react";
import { Pause, Play } from "lucide-react";

// A perspective wireframe. Draw from the horizon forwards, hiding the grid
// behind each ridge. Coordinates are relative to the canvas size.
export default function Terrain() {
  const canvas = useRef(null);
  const [motion, setMotion] = useState(false);
  useEffect(() => {
    setMotion(!matchMedia("(prefers-reduced-motion: reduce)").matches);
  }, []);
  useEffect(() => {
    const el = canvas.current,
      ctx = el.getContext("2d");
    let width,
      height,
      frame,
      last = 0,
      visible = true;
    let phase = Number(el.dataset.phase || 0);
    function paint() {
      ctx.clearRect(0, 0, width, height);
      const cols = 88;
      let previous = [];
      for (let i = 0; i <= 58; i++) {
        const z = (i + (phase % 1)) / 59;
        const points = [];
        for (let j = 0; j <= cols; j++) {
          const t = j / cols;
          const x = (t - 0.53) * (0.69 + 1.45 * z) + 0.55;
          const u = x * 9 + z * 3 + phase * 0.045;
          const ridge =
            Math.exp(-((x - 0.64) ** 2) / 0.052) *
              (0.27 + 0.13 * Math.cos(z * 7 + phase * 0.06)) +
            Math.exp(-((x - 0.25) ** 2) / 0.021) * 0.19;
          const ripples =
            0.065 * Math.sin(u + z * 4) +
            0.037 * Math.cos(2 * u - z * 6) +
            0.019 * Math.sin(4 * u + z * 4);
          const y =
            0.46 +
            0.64 * z * z -
            (ridge + ripples) * (0.84 + 0.24 * Math.sin(z * 10));
          points.push([x * width, y * height]);
        }
        ctx.beginPath();
        points.forEach(([x, y]) => ctx.lineTo(x, y));
        ctx.lineTo(width, height * 1.6);
        ctx.lineTo(-width, height * 1.6);
        ctx.fillStyle = "#090b0e";
        ctx.fill();
        ctx.lineWidth = 1;
        ctx.strokeStyle =
          "rgba(193,255,76," + (0.24 + 0.65 * Math.sin(z * Math.PI)) + ")";
        ctx.stroke();
        if (i) {
          ctx.beginPath();
          points.forEach(([x, y], j) => {
            ctx.moveTo(x, y);
            ctx.lineTo(...previous[j]);
          });
          ctx.strokeStyle = "rgba(180,244,73," + (0.16 + 0.3 * z) + ")";
          ctx.stroke();
        }
        previous = points;
      }
    }
    function tick(time) {
      if (motion && visible) frame = requestAnimationFrame(tick);
      if (time - last < 42) return;
      phase += Math.min(80, time - last) * 0.00086;
      last = time;
      el.dataset.phase = phase;
      paint();
    }
    const resize = new ResizeObserver(() => {
      width = el.clientWidth;
      height = el.clientHeight;
      // One canvas pixel per CSS pixel, even on high-density screens: there
      // a 1px line is more than one device pixel wide, which the browser
      // draws as an outline instead of a hairline, about six times slower
      // (57 ms a frame instead of 9 at twice the density). Scaled up by the
      // browser, the lines keep the same width, only a little softer.
      el.width = width;
      el.height = height;
      paint();
    });
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      cancelAnimationFrame(frame);
      if (visible && motion) frame = requestAnimationFrame(tick);
    });
    resize.observe(el);
    observer.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      resize.disconnect();
    };
  }, [motion]);
  return (
    <>
      <div className="terrain" aria-hidden="true">
        <canvas ref={canvas} />
      </div>
      <button
        className="motion"
        aria-label={motion ? "Pause animation" : "Play animation"}
        onClick={() => setMotion(!motion)}
      >
        {motion ? <Pause /> : <Play />}
      </button>
    </>
  );
}
