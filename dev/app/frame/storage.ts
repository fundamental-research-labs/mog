// A sandboxed frame has no origin, so reading `localStorage` throws. Preferences then last as long
// as the page. Imported first: some modules read their preferences as they load.
for (const name of ['localStorage', 'sessionStorage'] as const) {
  try {
    void window[name];
  } catch {
    const kept = new Map<string, string>();
    const storage: Storage = {
      get length() {
        return kept.size;
      },
      clear: () => kept.clear(),
      getItem: (key) => kept.get(String(key)) ?? null,
      key: (index) => [...kept.keys()][index] ?? null,
      removeItem: (key) => void kept.delete(String(key)),
      setItem: (key, value) => void kept.set(String(key), String(value)),
    };
    Object.defineProperty(window, name, { configurable: true, value: storage });
  }
}
