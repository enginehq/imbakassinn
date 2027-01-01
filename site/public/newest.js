// Points the download buttons straight at the newest release on GitHub. Without this, or when GitHub
// doesn't answer, they open the page for the newest release, so they're never out of date.
fetch("https://api.github.com/repos/enginehq/imbakassinn/releases/latest")
  .then((answer) => (answer.ok ? answer.json() : Promise.reject(answer.status)))
  .then(({ tag_name, assets }) => {
    const files = { mac: /^Imbakassinn-[\d.]+\.zip$/, windows: /^Imbakassinn-[\d.]+\.exe$/ };
    for (const button of document.querySelectorAll("[data-download]")) {
      const file = assets.find(({ name }) => files[button.dataset.download].test(name));
      if (!file) continue;
      button.href = file.browser_download_url;
      // A file needs no window of its own.
      button.removeAttribute("target");
    }
    document.querySelector("[data-version]").textContent = `Útgáfa ${tag_name.replace(/^v/, "")}`;
  })
  .catch(() => {});
