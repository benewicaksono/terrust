/** Follow a pointer drag along one axis, reporting how far it has moved. */
export function dragResize(e: PointerEvent, axis: "x" | "y", onMove: (delta: number) => void, onEnd?: () => void) {
  if (e.button !== 0) return;
  e.preventDefault();
  const start = axis === "x" ? e.clientX : e.clientY;
  document.body.classList.add("resizing");
  document.body.style.cursor = axis === "x" ? "col-resize" : "row-resize";
  const move = (ev: PointerEvent) => onMove((axis === "x" ? ev.clientX : ev.clientY) - start);
  const up = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    document.body.classList.remove("resizing");
    document.body.style.cursor = "";
    onEnd?.();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}

export function storedNumber(key: string, fallback: number): number {
  const v = Number(localStorage.getItem(key));
  return Number.isFinite(v) && v > 0 ? v : fallback;
}
