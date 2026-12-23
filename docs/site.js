(() => {
  const versionsUrl = "versions.json";
  const latestReleaseUrl =
    "https://api.github.com/repos/szanlin/china-greenpower-kpi/releases/latest";

  const setText = (selector, value) => {
    if (!value) return;
    document.querySelectorAll(selector).forEach((node) => {
      node.textContent = value;
    });
  };

  const setAssetLinks = (kind, url) => {
    if (!url) return;
    document.querySelectorAll(`[data-asset-kind="${kind}"]`).forEach((link) => {
      link.href = url;
    });
  };

  const setAssetHash = (kind, sha256) => {
    if (!sha256) return;
    document.querySelectorAll(`[data-hash="${kind}"]`).forEach((node) => {
      node.textContent = sha256;
    });
  };

  const applyVersion = (version, releasePage) => {
    setText("[data-version]", version);
    if (releasePage) {
      document.querySelectorAll("[data-release-page]").forEach((link) => {
        link.href = releasePage;
      });
    }
  };

  const applyLocalMetadata = (data) => {
    if (!data) return;
    applyVersion(data.version, data.release_page);
    const assets = data.assets || {};
    for (const [kind, asset] of Object.entries(assets)) {
      setAssetLinks(kind, asset.url);
      if (asset.size) setText(`[data-size="${kind}"]`, asset.size);
      if (asset.sha256) setAssetHash(kind, asset.sha256);
    }
    return true;
  };

  const applyLatestRelease = (release) => {
    if (!release || !release.tag_name) return false;
    const version = release.tag_name.replace(/^v/, "");
    applyVersion(version, release.html_url);
    const assets = release.assets || [];
    for (const asset of assets) {
      if (/^WSPViewer_.*_setup\.exe$/i.test(asset.name)) {
        setAssetLinks("windows", asset.browser_download_url);
      } else if (/^wspviewer_.*_amd64\.deb$/i.test(asset.name)) {
        setAssetLinks("linux", asset.browser_download_url);
      } else if (asset.name === "SHA256SUMS") {
        setAssetLinks("checksums", asset.browser_download_url);
      } else if (asset.name === "rules.db") {
        setAssetLinks("database", asset.browser_download_url);
        if (asset.size) {
          setText('[data-size="database"]', (asset.size / (1024 * 1024)).toFixed(1) + " MB");
        }
      }
    }
    return true;
  };

  const loadLocalMetadata = async () => {
    try {
      const response = await fetch(versionsUrl, { cache: "no-store" });
      if (!response.ok) return null;
      return await response.json();
    } catch {
      return null;
    }
  };

  const loadLatestRelease = async () => {
    try {
      const response = await fetch(latestReleaseUrl, {
        headers: { Accept: "application/vnd.github+json" },
        cache: "no-store",
      });
      if (!response.ok) return null;
      return await response.json();
    } catch {
      return null;
    }
  };

  const note = document.querySelector("[data-release-note]");
  const initialNote = note ? note.innerHTML : "";

  const renderReleaseNote = (release) => {
    if (!note) return;
    if (release && release.tag_name) {
      note.innerHTML =
        `<strong>发布状态：</strong>已同步 GitHub 最新 Release（${release.tag_name}）。` +
        `下载按钮与校验文件已指向该版本资产；如遇 404，请前往 ` +
        `<a href="${release.html_url}">GitHub Release</a> 查看附件。`;
    } else if (initialNote) {
      note.innerHTML = initialNote;
    }
  };

  (async () => {
    const local = await loadLocalMetadata();
    applyLocalMetadata(local);

    // GitHub API is optional: the static page and versions.json remain usable offline.
    const release = await loadLatestRelease();
    applyLatestRelease(release);
    renderReleaseNote(release);
  })();
})();
