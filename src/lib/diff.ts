/** Line diff (Myers) between two texts, grouped into hunks with context. */

export interface DiffLine {
  kind: "same" | "add" | "del";
  text: string;
  /** Line numbers in the left and right texts (1-based), null when absent. */
  a: number | null;
  b: number | null;
}

export interface Hunk {
  lines: DiffLine[];
}

function myers(a: string[], b: string[]): DiffLine[] {
  const n = a.length;
  const m = b.length;
  const max = n + m;
  // Padded so the [-d-1, d+1] window never starts below index 0.
  const off = max + 2;
  const v = new Int32Array(2 * max + 5);
  // Only the [-d-1, d+1] window of each step is kept, so memory grows with the
  // number of differences, not with differences × file length.
  const trace: Int32Array[] = [];
  outer: for (let d = 0; d <= max; d++) {
    if (d > MAX_EDITS) throw new Error("These files are too different to compare here.");
    trace.push(v.slice(off - d - 1, off + d + 2));
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[off + k - 1] < v[off + k + 1]) ? v[off + k + 1] : v[off + k - 1] + 1;
      let y = x - k;
      while (x < n && y < m && a[x] === b[y]) {
        x++;
        y++;
      }
      v[off + k] = x;
      if (x >= n && y >= m) break outer;
    }
  }
  // Walk back through the trace to recover the edit script.
  const out: DiffLine[] = [];
  let x = n;
  let y = m;
  for (let d = trace.length - 1; d >= 0; d--) {
    const window = trace[d];
    const at = (k: number) => window[k + d + 1];
    const k = x - y;
    const prevK = k === -d || (k !== d && at(k - 1) < at(k + 1)) ? k + 1 : k - 1;
    const prevX = at(prevK);
    const prevY = prevX - prevK;
    while (x > prevX && y > prevY) {
      out.push({ kind: "same", text: a[x - 1], a: x, b: y });
      x--;
      y--;
    }
    if (d > 0) {
      if (x === prevX) out.push({ kind: "add", text: b[y - 1], a: null, b: y });
      else out.push({ kind: "del", text: a[x - 1], a: x, b: null });
    }
    x = prevX;
    y = prevY;
  }
  return out.reverse();
}

export const DIFF_LIMIT = 40000;
const MAX_EDITS = 6000;

export function diffLines(left: string, right: string): DiffLine[] {
  const a = left.replace(/\r\n/g, "\n").split("\n");
  const b = right.replace(/\r\n/g, "\n").split("\n");
  if (a.length + b.length > DIFF_LIMIT) throw new Error("These files are too long to compare here.");
  return myers(a, b);
}

/** Changed regions with `context` unchanged lines around them. */
export function hunks(lines: DiffLine[], context = 3): Hunk[] {
  const out: Hunk[] = [];
  let current: DiffLine[] | null = null;
  let lastChange = -Infinity;
  lines.forEach((line, i) => {
    if (line.kind !== "same") {
      if (!current || i - lastChange > context * 2) {
        current = lines.slice(Math.max(0, i - context), i);
        out.push({ lines: current });
      } else {
        current.push(...lines.slice(current.length ? lastChange + 1 : i, i));
      }
      current.push(line);
      lastChange = i;
    }
  });
  // Trailing context.
  for (const h of out) {
    const lastLine = h.lines[h.lines.length - 1];
    const index = lines.indexOf(lastLine);
    h.lines.push(...lines.slice(index + 1, index + 1 + context).filter((l) => l.kind === "same"));
  }
  return out;
}
