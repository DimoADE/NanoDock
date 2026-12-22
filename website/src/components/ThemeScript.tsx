export function ThemeScript() {
  const code = `(() => {
    const root = document.documentElement;
    if (root.classList.contains('light') || root.classList.contains('dark')) return;
    const match = document.cookie.match(/(?:^|; )nanodock-theme=(light|dark)/);
    const theme = match ? match[1] : 'light';
    root.classList.add(theme);
  })();`;
  return <script dangerouslySetInnerHTML={{ __html: code }} />;
}
