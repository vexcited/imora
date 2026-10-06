// the chosen theme before the first paint, a file of its own for the content security policy.
(() => {
  let theme = "system";
  try {
    theme = localStorage.getItem("imora.theme") || "system";
  } catch {}
  const dark = theme === "dark" || (theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
})();
