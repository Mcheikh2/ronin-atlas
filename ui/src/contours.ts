// The faint contour lines printed under every plate: marching squares over a smooth, seeded
// height field, with every fifth line a little darker like the index contours of a topographic map.

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function drawContours(canvas: HTMLCanvasElement): void {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const W = window.innerWidth;
  const H = window.innerHeight;
  canvas.width = Math.round(W * dpr);
  canvas.height = Math.round(H * dpr);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, W, H);

  const rand = mulberry32(1871);
  const hills = Array.from({ length: 9 }, () => ({
    x: rand() * 1700 - 50,
    y: rand() * 1100 - 50,
    r: 160 + rand() * 340,
    a: (rand() - 0.35) * 1.6,
  }));
  const waves = Array.from({ length: 4 }, () => ({
    kx: (rand() - 0.5) * 0.011,
    ky: (rand() - 0.5) * 0.011,
    p: rand() * Math.PI * 2,
    a: 0.08 + rand() * 0.1,
  }));
  // The field is defined on a 1600 x 1000 sheet and stretched to the window.
  const sx = 1600 / Math.max(W, 1);
  const sy = 1000 / Math.max(H, 1);
  const field = (px: number, py: number) => {
    const x = px * sx;
    const y = py * sy;
    let v = 0;
    for (const hl of hills) {
      const dx = x - hl.x;
      const dy = y - hl.y;
      v += hl.a * Math.exp(-(dx * dx + dy * dy) / (hl.r * hl.r));
    }
    for (const w of waves) v += w.a * Math.sin(w.kx * x + w.ky * y + w.p);
    return v;
  };

  const cell = 9;
  const cols = Math.ceil(W / cell) + 1;
  const rows = Math.ceil(H / cell) + 1;
  const grid = new Float32Array(cols * rows);
  let lo = Infinity;
  let hi = -Infinity;
  for (let j = 0; j < rows; j++) {
    for (let i = 0; i < cols; i++) {
      const v = field(i * cell, j * cell);
      grid[j * cols + i] = v;
      lo = Math.min(lo, v);
      hi = Math.max(hi, v);
    }
  }
  const step = (hi - lo) / 26;
  let index = 0;
  for (let t = lo + step; t < hi; t += step, index++) {
    ctx.beginPath();
    for (let j = 0; j < rows - 1; j++) {
      for (let i = 0; i < cols - 1; i++) {
        const a = grid[j * cols + i];
        const b = grid[j * cols + i + 1];
        const c = grid[(j + 1) * cols + i + 1];
        const d = grid[(j + 1) * cols + i];
        const code = (a > t ? 8 : 0) | (b > t ? 4 : 0) | (c > t ? 2 : 0) | (d > t ? 1 : 0);
        if (code === 0 || code === 15) continue;
        const x0 = i * cell;
        const y0 = j * cell;
        const top = (): [number, number] => [x0 + ((t - a) / (b - a)) * cell, y0];
        const right = (): [number, number] => [x0 + cell, y0 + ((t - b) / (c - b)) * cell];
        const bottom = (): [number, number] => [x0 + ((t - d) / (c - d)) * cell, y0 + cell];
        const left = (): [number, number] => [x0, y0 + ((t - a) / (d - a)) * cell];
        const seg = (p: [number, number], q: [number, number]) => {
          ctx.moveTo(p[0], p[1]);
          ctx.lineTo(q[0], q[1]);
        };
        switch (code) {
          case 1:
          case 14:
            seg(left(), bottom());
            break;
          case 2:
          case 13:
            seg(bottom(), right());
            break;
          case 3:
          case 12:
            seg(left(), right());
            break;
          case 4:
          case 11:
            seg(top(), right());
            break;
          case 6:
          case 9:
            seg(top(), bottom());
            break;
          case 7:
          case 8:
            seg(left(), top());
            break;
          case 5:
            seg(top(), right());
            seg(left(), bottom());
            break;
          case 10:
            seg(left(), top());
            seg(bottom(), right());
            break;
        }
      }
    }
    const major = index % 5 === 4;
    ctx.strokeStyle = major ? "rgba(28, 26, 22, 0.085)" : "rgba(28, 26, 22, 0.045)";
    ctx.lineWidth = major ? 1.1 : 0.8;
    ctx.stroke();
  }
}
