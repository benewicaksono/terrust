/** For each open panel, where the keyboard was before it: nearest first. */
const origins = new Map<HTMLElement, HTMLElement[]>();

/**
 * For anything that opens over the rest of the window (`use:takeFocus`): moves
 * the keyboard into it — to its `autofocus` element, or else the panel itself —
 * and gives it back when the panel goes. Without this, keys such as Delete
 * would still reach the view behind, because Svelte's own `autofocus` does
 * nothing while another element has focus.
 */
export function takeFocus(panel: HTMLElement) {
  const before = document.activeElement;
  const back = before instanceof HTMLElement && !panel.contains(before) ? [before] : [];
  // Opened from another panel, such as a menu that is about to go: remember
  // where that one came from too.
  for (const [other, origin] of origins) if (other.contains(before)) back.push(...origin);
  origins.set(panel, back);

  if (!panel.contains(before)) {
    (panel.querySelector<HTMLElement>("[autofocus]") ?? panel).focus({ preventScroll: true });
  }
  return {
    destroy() {
      origins.delete(panel);
      const now = document.activeElement;
      if (!now || now === document.body || panel.contains(now)) back.find((e) => e.isConnected && !panel.contains(e))?.focus({ preventScroll: true });
    },
  };
}
