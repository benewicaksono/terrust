import type { ITheme } from "@xterm/xterm";

/** The colours that make one appearance; text and controls follow from light or dark. */
export interface Theme {
  id: string;
  name: string;
  /** Behind terminals, files and other content. */
  window: string;
  /** Title bar, list columns, code and log boxes. */
  chrome: string;
  sidebar: string;
  /** Cards, sheets, menus. */
  elevated: string;
  accent: string;
}

export const darkThemes: Theme[] = [
  { id: "graphite", name: "Graphite", window: "#1c1c1e", chrome: "#29292b", sidebar: "#232325", elevated: "#2c2c2e", accent: "#0a84ff" },
  { id: "midnight", name: "Midnight", window: "#0f1626", chrome: "#192338", sidebar: "#141c30", elevated: "#1e2941", accent: "#3b78f5" },
  { id: "forest", name: "Forest", window: "#111a17", chrome: "#1b2824", sidebar: "#16211d", elevated: "#21312b", accent: "#1e8f63" },
  { id: "ember", name: "Ember", window: "#1d1613", chrome: "#2b211c", sidebar: "#241b17", elevated: "#342720", accent: "#d1561e" },
  { id: "plum", name: "Plum", window: "#1a1424", chrome: "#281f37", sidebar: "#21192f", elevated: "#312642", accent: "#9759ee" },
  { id: "black", name: "Black", window: "#000000", chrome: "#141416", sidebar: "#0b0b0c", elevated: "#1c1c1e", accent: "#0a84ff" },
];

export const lightThemes: Theme[] = [
  { id: "snow", name: "Snow", window: "#ffffff", chrome: "#f4f4f5", sidebar: "#ececee", elevated: "#fbfbfc", accent: "#007aff" },
  { id: "sand", name: "Sand", window: "#fdfaf3", chrome: "#f4eee1", sidebar: "#ebe3d3", elevated: "#fffdf8", accent: "#b0560f" },
  { id: "mist", name: "Mist", window: "#f7fafc", chrome: "#e9eff5", sidebar: "#dfe7ef", elevated: "#ffffff", accent: "#1f6fb5" },
  { id: "sage", name: "Sage", window: "#f8fbf7", chrome: "#e8f0e7", sidebar: "#dde8dc", elevated: "#fdfffc", accent: "#2c7a4b" },
  { id: "blush", name: "Blush", window: "#fff9f9", chrome: "#f8ebec", sidebar: "#f1dfe1", elevated: "#fffdfd", accent: "#c0375b" },
  { id: "lavender", name: "Lavender", window: "#fbf9ff", chrome: "#efeaf8", sidebar: "#e5def2", elevated: "#fefdff", accent: "#7048c8" },
];

export function pickTheme(dark: boolean, id: string): Theme {
  const list = dark ? darkThemes : lightThemes;
  return list.find((t) => t.id === id) ?? list[0];
}

const darkAnsi: ITheme = {
  foreground: "#e6e6ea", cursor: "#e6e6ea",
  black: "#3a3a3c", red: "#ff6961", green: "#3ddc6a", yellow: "#ffd426", blue: "#4a9dff",
  magenta: "#da8fff", cyan: "#70d7ff", white: "#d1d1d6",
  brightBlack: "#8e8e93", brightRed: "#ff8a84", brightGreen: "#7af09a", brightYellow: "#ffe066",
  brightBlue: "#7ab8ff", brightMagenta: "#e7b3ff", brightCyan: "#a3e7ff", brightWhite: "#ffffff",
};
const lightAnsi: ITheme = {
  foreground: "#1d1d1f", cursor: "#1d1d1f",
  black: "#1d1d1f", red: "#c9281e", green: "#1f8a3b", yellow: "#a16a00", blue: "#0058d0",
  magenta: "#a033c9", cyan: "#00788c", white: "#aeaeb2",
  brightBlack: "#6e6e73", brightRed: "#e0392e", brightGreen: "#28a745", brightYellow: "#b88200",
  brightBlue: "#0a6cf0", brightMagenta: "#b84fe0", brightCyan: "#0092a8", brightWhite: "#3a3a3c",
};

/** The matching terminal colours. The background is fully clear: the pane
 *  behind the text paints it, see-through or not. */
export function terminalTheme(dark: boolean, theme: Theme): ITheme {
  return {
    ...(dark ? darkAnsi : lightAnsi),
    background: `${theme.window}00`,
    cursorAccent: theme.window,
    selectionBackground: `${theme.accent}${dark ? "61" : "3d"}`,
  };
}
