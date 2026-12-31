// Crisp 24x24 Lucide-style stroke SVG icon library for ptools uTools UI.
const PATHS = {
  grid: `<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>`,
  search: `<circle cx="11" cy="11" r="7.5"/><path d="m20 20-3.8-3.8"/>`,
  calc: `<rect x="4" y="2.5" width="16" height="19" rx="2.5"/><path d="M8 6.5h8"/><path d="M8 11.5h2"/><path d="M14 11.5h2"/><path d="M8 15.5h2"/><path d="M14 15.5h2"/><path d="M8 19h8"/>`,
  terminal: `<rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="m7 9.5 3.5 3-3.5 3"/><path d="M13 15.5h4"/>`,
  plugins: `<rect x="3.5" y="3.5" width="7" height="7" rx="1.6"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.6"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.6"/><path d="m17 3 4 4-4 4-4-4Z"/>`,
  keyboard: `<rect x="2.5" y="5" width="19" height="14" rx="2.5"/><path d="M6.5 9.5h.01M10 9.5h.01M13.5 9.5h.01M17 9.5h.01M7.5 13h.01M11 13h.01M14.5 13h.01M17.5 13h.01"/><path d="M8 16h8"/>`,
  settings: `<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>`,
  play: `<polygon points="6.5 4.5 19.5 12 6.5 19.5 6.5 4.5"/>`,
  shield: `<path d="M12 2.5 19.5 5.5v6c0 4.6-3.2 8.2-7.5 10-4.3-1.8-7.5-5.4-7.5-10v-6Z"/>`,
  folder: `<path d="M3 6.5A2 2 0 0 1 5 4.5h4.2l2 2.2H19a2 2 0 0 1 2 2v8.8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>`,
  copy: `<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>`,
  trash: `<path d="M4 6.5h16"/><path d="M9.5 3.5h5"/><path d="M6.5 6.5 7.5 19.5a2 2 0 0 0 2 1.8h5a2 2 0 0 0 2-1.8l1-13"/><path d="M10 11v5.5M14 11v5.5"/>`,
  refresh: `<path d="M20 11a8 8 0 1 0 2 5.3"/><path d="M20 4v7h-7"/>`,
  download: `<path d="M12 3.5v11.5"/><path d="m7.5 10.5 4.5 4.5 4.5-4.5"/><path d="M4 17.5v2a1.5 1.5 0 0 0 1.5 1.5h13a1.5 1.5 0 0 0 1.5-1.5v-2"/>`,
  external: `<path d="M15 3.5h5.5V9"/><path d="M10 14 20.5 3.5"/><path d="M18 13v5.5a2 2 0 0 1-2 2H5.5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2H11"/>`,
  history: `<path d="M3.5 12a8.5 8.5 0 1 0 2.5-6"/><path d="M3.5 4v4.5H8"/><path d="M12 7.5v5l3.2 2"/>`,
  power: `<path d="M12 3v8"/><path d="M18.4 6.6a8 8 0 1 1-12.8 0"/>`,
  plus: `<path d="M12 5v14M5 12h14"/>`,
  close: `<path d="M17 7 7 17M7 7l10 10"/>`,
  back: `<path d="m14.5 6-6 6 6 6"/>`,
  chevron: `<path d="m9.5 6 6 6-6 6"/>`,
  check: `<path d="m5 12.5 4.5 4.5 9.5-9.5"/>`,
  app: `<rect x="3.5" y="3.5" width="17" height="17" rx="3.5"/><path d="M3.5 9h17"/><path d="M9 9v11.5"/>`,
  spark: `<path d="M12 3 14.3 9.7 21 12l-6.7 2.3L12 21l-2.3-6.7L3 12l6.7-2.3Z"/>`,
  rotateCcw: `<path d="M3.5 12a8.5 8.5 0 1 0 3-6.5L3.5 8"/><path d="M3.5 3.5V8H8"/>`,
  pin: `<path d="M9 3.5h6"/><path d="M10 3.5v5.2L6.5 12.5a1 1 0 0 0 .8 1.6h9.4a1 1 0 0 0 .8-1.6L14 8.7V3.5"/><path d="M12 14v6.5"/>`,
  clear: `<path d="M4 7h16"/><path d="M7 7l1 13a1 1 0 0 0 1 1h6a1 1 0 0 0 1-1l1-13"/><path d="M9.5 4h5"/>`,
};

export function svg(name, size = 16, strokeWidth = 1.85) {
  const d = PATHS[name] || PATHS.app;
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${strokeWidth}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
}
