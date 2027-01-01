try {
  const kept = localStorage.getItem("tmail_theme");
  if (kept) document.documentElement.dataset.theme = kept;
} catch {}
