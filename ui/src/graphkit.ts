// Shared sigma.js setup for the network plates: atlas colours, labels with a paper halo, a hover
// card in the same style, and a seeded starting layout so the drawing is the same on every visit.

import Graph from "graphology";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import type { Settings } from "sigma/settings";
import type { NodeDisplayData, PartialButFor } from "sigma/types";

export const INK = "#1c1a16";
// WebGL draws translucent dark colours lighter than the paper behind the canvas (the colour is not
// premultiplied), so faint lines use opaque mixes of ink and paper instead.
export const INK_FAINT = "#c9c3b6";
export const INK_HAIR = "#dcd5c7";
export const INK_MUTED = "#8a8070";
export const OXIDE = "#a2381f";
export const OXIDE_FAINT = "#d0a08f";
export const PAPER = "#f2ecdf";

type LabelData = PartialButFor<NodeDisplayData, "x" | "y" | "size" | "label" | "color">;

export function drawLabel(ctx: CanvasRenderingContext2D, data: LabelData, settings: Settings): void {
  if (!data.label) return;
  const size = settings.labelSize;
  ctx.font = `${settings.labelWeight} ${size}px ${settings.labelFont}`;
  ctx.lineJoin = "round";
  ctx.lineWidth = 4;
  ctx.strokeStyle = PAPER;
  const x = data.x + data.size + 4;
  const y = data.y + size / 3;
  ctx.strokeText(data.label, x, y);
  ctx.fillStyle = data.color === OXIDE ? OXIDE : INK;
  ctx.fillText(data.label, x, y);
}

export function drawHover(ctx: CanvasRenderingContext2D, data: LabelData, settings: Settings): void {
  const size = settings.labelSize;
  ctx.font = `${settings.labelWeight} ${size}px ${settings.labelFont}`;
  const label = data.label ?? "";
  const w = ctx.measureText(label).width + 12;
  const x = data.x + data.size + 3;
  const y = data.y - size / 2 - 5;
  ctx.fillStyle = PAPER;
  ctx.strokeStyle = INK;
  ctx.lineWidth = 1;
  ctx.fillRect(x, y, w, size + 10);
  ctx.strokeRect(x + 0.5, y + 0.5, w - 1, size + 9);
  ctx.beginPath();
  ctx.arc(data.x, data.y, data.size + 3, 0, Math.PI * 2);
  ctx.stroke();
  ctx.fillStyle = data.color === OXIDE ? OXIDE : INK;
  ctx.fillText(label, x + 6, data.y + size / 3);
}

export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Places nodes on a disc by group (top folder) so that ForceAtlas2 starts from a stable picture. */
export function seedPositions(g: Graph, groupOf: (node: string) => string): void {
  const groups = [...new Set(g.nodes().map(groupOf))].sort();
  const index = new Map(groups.map((gr, i) => [gr, i]));
  const rand = mulberry32(42);
  g.forEachNode((n) => {
    const gi = index.get(groupOf(n)) ?? 0;
    const angle = (gi / Math.max(groups.length, 1)) * Math.PI * 2 + (rand() - 0.5) * 0.5;
    const r = 40 + rand() * 60;
    g.mergeNodeAttributes(n, { x: Math.cos(angle) * r, y: Math.sin(angle) * r });
  });
}

/** ForceAtlas2 with strong gravity, so that files with few links stay near the rest of the map
 * instead of drifting to the edge and shrinking everything else. */
export function layout(g: Graph, iterations: number): void {
  if (g.order < 2) return;
  const inferred = forceAtlas2.inferSettings(g);
  forceAtlas2.assign(g, {
    iterations,
    settings: { ...inferred, barnesHutOptimize: g.order > 400, adjustSizes: false, gravity: 0.6, scalingRatio: 12, slowDown: 4, strongGravityMode: true, outboundAttractionDistribution: true },
  });
}

/** A sigma renderer that follows its container's size: views are built before they are attached to
 * the page, so the container starts with no width and gets one a moment later. */
export function makeRenderer(g: Graph, container: HTMLElement, extra: Partial<Settings> = {}): Sigma {
  const renderer = createSigma(g, container, extra);
  const ro = new ResizeObserver(() => {
    if (container.clientWidth > 0 && container.clientHeight > 0) {
      renderer.resize(true);
      renderer.refresh();
    }
  });
  ro.observe(container);
  renderer.once("kill", () => ro.disconnect());
  return renderer;
}

function createSigma(g: Graph, container: HTMLElement, extra: Partial<Settings>): Sigma {
  return new Sigma(g, container, {
    allowInvalidContainer: true,
    renderLabels: true,
    labelFont: '"IBM Plex Mono", Consolas, monospace',
    labelSize: 11,
    labelWeight: "400",
    labelColor: { color: INK },
    labelDensity: 0.6,
    labelGridCellSize: 90,
    labelRenderedSizeThreshold: 8,
    defaultNodeColor: INK,
    defaultEdgeColor: INK_FAINT,
    defaultEdgeType: "arrow",
    defaultDrawNodeLabel: drawLabel,
    defaultDrawNodeHover: drawHover,
    zIndex: true,
    minCameraRatio: 0.03,
    maxCameraRatio: 4,
    stagePadding: 40,
    ...extra,
  });
}

export function focusNode(renderer: Sigma, node: string, ratio = 0.35): void {
  const d = renderer.getNodeDisplayData(node);
  if (!d) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  renderer.getCamera().animate({ x: d.x, y: d.y, ratio }, { duration: reduce ? 0 : 500 });
}
