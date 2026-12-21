// Bridge between xterm.js and Ferry's ConPTY session (TerminalWindow.cs).
// Host -> page: every message is output text. Page -> host: {t:'ready'|'size', c, r} and {t:'in', d}.
(() => {
  const light = matchMedia('(prefers-color-scheme: light)').matches;
  const term = new Terminal({
    cursorBlink: true,
    fontFamily: '"Cascadia Mono", Consolas, monospace',
    fontSize: 14,
    scrollback: 5000,
    theme: light
      ? { background: '#ffffff', foreground: '#1f1f1f', cursor: '#1f1f1f', selectionBackground: '#add6ff' }
      : { background: '#0c0c0c', foreground: '#cccccc' },
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open(document.getElementById('terminal'));

  const post = (m) => window.chrome.webview.postMessage(m);
  term.onData((d) => post({ t: 'in', d }));
  term.onResize(({ cols, rows }) => post({ t: 'size', c: cols, r: rows }));
  // Ctrl+C copies when text is selected (else it goes to the shell as an interrupt); Ctrl+V pastes natively.
  term.attachCustomKeyEventHandler((e) => {
    if (e.type === 'keydown' && e.ctrlKey && !e.altKey && e.key === 'c' && term.hasSelection()) {
      navigator.clipboard.writeText(term.getSelection());
      term.clearSelection();
      return false;
    }
    return true;
  });
  window.chrome.webview.addEventListener('message', (e) => term.write(e.data));
  window.addEventListener('focus', () => term.focus());

  new ResizeObserver(() => fit.fit()).observe(document.body);
  fit.fit();
  post({ t: 'ready', c: term.cols, r: term.rows });
  term.focus();
})();
