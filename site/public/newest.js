// Points the download button straight at the newest release on GitHub. Without this, or when GitHub
// doesn't answer, it opens the page for the newest release, so it's never out of date.
fetch("https://api.github.com/repos/enginehq/imbakassinn/releases/latest")
  .then((answer) => (answer.ok ? answer.json() : Promise.reject(answer.status)))
  .then(({ tag_name, assets }) => {
    const mac = assets.find(({ name }) => /^Imbakassinn-[\d.]+\.zip$/.test(name));
    if (!mac) return;
    const button = document.querySelector("[data-download]");
    button.href = mac.browser_download_url;
    // A file needs no window of its own.
    button.removeAttribute("target");
    document.querySelector("[data-version]").textContent = `Útgáfa ${tag_name.replace(/^v/, "")}`;
  })
  .catch(() => {});
