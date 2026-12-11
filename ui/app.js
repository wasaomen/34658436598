(() => {
const isTauri = !!(window.__TAURI__ && window.__TAURI__.core);

async function demoInvoke(cmd, args) {
  if (cmd === "load_catalog") {
    const response = await fetch("../apps.json");
    if (!response.ok) throw new Error("apps.json not found");
    const data = await response.json();
    return Array.isArray(data) ? data : (data.apps || []);
  }
  if (cmd === "get_installed") {
    const saved = localStorage.getItem("relauncher-demo-installed");
    return saved ? JSON.parse(saved) : {};
  }
  if (cmd === "open_folder" || cmd === "launch_app") return;
  if (cmd === "check_updates") return [];
  if (cmd === "uninstall_app") {
    const db = await demoInvoke("get_installed");
    delete db[args.id];
    localStorage.setItem("relauncher-demo-installed", JSON.stringify(db));
    return;
  }
  if (cmd === "install_app") {
    const db = await demoInvoke("get_installed");
    db[args.entry.id] = { version: args.entry.version, path: "", installed_at: String(Date.now()) };
    localStorage.setItem("relauncher-demo-installed", JSON.stringify(db));
    return;
  }
  throw new Error("Unavailable in browser preview: " + cmd);
}

const invoke = isTauri
  ? (...args) => window.__TAURI__.core.invoke(...args)
  : (cmd, args) => demoInvoke(cmd, args);
const listen = isTauri
  ? (...args) => window.__TAURI__.event.listen(...args)
  : async (name, callback) => {
      const timer = setInterval(() => callback({ payload: { id: window.__busyId, frac: 1 } }), 100);
      return () => clearInterval(timer);
    };

const palette = ["#1473e6", "#7a36c5", "#d9463a", "#e88a17", "#299b72", "#287bd1", "#9c3cad", "#506ed8"];
const state = {
  apps: [],
  installed: {},
  view: "home",
  category: "すべて",
  query: "",
  busy: false,
  busyId: null,
  selectedId: null,
  updates: {},
  favorites: new Set(JSON.parse(localStorage.getItem("relauncher-favorites") || "[]"))
};

const $ = (id) => document.getElementById(id);
const homeView = $("home-view");
const catalogView = $("catalog-view");

function setStatus(text) {
  $("status").textContent = text;
}

function iconColor(id) {
  let hash = 0;
  for (const char of id) hash = (hash * 31 + char.charCodeAt(0)) | 0;
  return palette[Math.abs(hash) % palette.length];
}

function isNewer(catalogVersion, installedVersion) {
  const parse = (value) => value.split(".").map((part) => parseInt(part, 10) || 0);
  const left = parse(catalogVersion);
  const right = parse(installedVersion);
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const difference = (left[i] || 0) - (right[i] || 0);
    if (difference) return difference > 0;
  }
  return false;
}

function effectiveVersion(app) {
  const update = state.updates[app.id];
  return (update && update.latestVersion) || app.version;
}

function appStatus(app) {
  const record = state.installed[app.id];
  if (!record) return "none";
  return isNewer(effectiveVersion(app), record.version) ? "update" : "installed";
}

function statusLabel(app) {
  const status = appStatus(app);
  if (status === "installed") return '<span class="pill installed">インストール済み</span>';
  if (status === "update") return '<span class="pill update">アップデートあり</span>';
  return '<span class="pill none">利用可能</span>';
}

function actionLabel(app) {
  const status = appStatus(app);
  if (state.busy && state.busyId === app.id) return "処理中…";
  if (status === "installed") return "開く";
  if (status === "update") return "更新";
  return "インストール";
}

function escapeHtml(value) {
  return String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function isFavorite(app) {
  return state.favorites.has(app.id);
}

function toggleFavorite(app) {
  if (state.favorites.has(app.id)) state.favorites.delete(app.id);
  else state.favorites.add(app.id);
  localStorage.setItem("relauncher-favorites", JSON.stringify([...state.favorites]));
  renderCurrent();
}

function appCard(app) {
  const initial = (app.name.match(/[a-z0-9]/i) || ["R"])[0].toUpperCase();
  const icon = app.icon
    ? `<div class="app-icon"><img src="${escapeHtml(app.icon)}" alt=""></div>`
    : `<div class="app-icon" style="background:${iconColor(app.id)}">${escapeHtml(initial)}</div>`;
  const installed = appStatus(app) !== "none";
  const fav = isFavorite(app);
  return `
    <article class="app-card" data-id="${escapeHtml(app.id)}">
      <button class="card-fav ${fav ? "on" : ""}" aria-label="お気に入り" title="お気に入り">
        <svg viewBox="0 0 24 24"><path d="m12 3.5 2.6 5.3 5.9.8-4.3 4.1 1 5.8-5.2-2.8-5.2 2.8 1-5.8L3.5 9.6l5.9-.8Z"/></svg>
      </button>
      <button class="card-menu" aria-label="詳細">•••</button>
      ${icon}
      <div class="app-name">${escapeHtml(app.name)}</div>
      <div class="app-meta">${escapeHtml(app.category || "General")} · v${escapeHtml(effectiveVersion(app))}</div>
      <div class="card-status">${statusLabel(app)}</div>
      <button class="card-action ${installed ? "launch" : ""}" ${state.busy ? "disabled" : ""}>${actionLabel(app)}</button>
    </article>`;
}

function filteredApps() {
  const query = state.query.trim().toLowerCase();
  return state.apps.filter((app) => {
    const matchesCategory = state.category === "すべて" || (app.category || "General") === state.category;
    const status = appStatus(app);
    const matchesView =
      state.view === "installed" ? status !== "none"
      : state.view === "updates" ? status === "update"
      : state.view === "favorites" ? state.favorites.has(app.id)
      : true;
    const matchesQuery = !query ||
      app.name.toLowerCase().includes(query) ||
      (app.description || "").toLowerCase().includes(query) ||
      (app.category || "").toLowerCase().includes(query);
    return matchesCategory && matchesView && matchesQuery;
  });
}

function heroIcon(app, cls) {
  if (app.icon) {
    return `<div class="${cls}"><img src="${escapeHtml(app.icon)}" alt=""></div>`;
  }
  const initial = (app.name.match(/[a-z0-9]/i) || ["R"])[0].toUpperCase();
  return `<div class="${cls}" style="background:${iconColor(app.id)}">${escapeHtml(initial)}</div>`;
}

function renderHome() {
  const featured = state.apps.find((app) => appStatus(app) !== "none") || state.apps[0];
  const recent = state.apps.slice(0, 4);

  const heroHtml = featured ? `
    <section class="hero">
      <div class="hero-app">
        ${heroIcon(featured, "hero-icon")}
        <div class="hero-copy">
          <div class="hero-eyebrow">${appStatus(featured) === "installed" ? "インストール済み" : appStatus(featured) === "update" ? "アップデートあり" : "アプリ"}</div>
          <h2>${escapeHtml(featured.name)}</h2>
          <p>${escapeHtml(featured.description || "")}</p>
          <div class="hero-meta">${escapeHtml(featured.category || "General")} · v${escapeHtml(effectiveVersion(featured))}</div>
          <button class="button primary" id="hero-action" ${state.busy ? "disabled" : ""}>${actionLabel(featured)}</button>
        </div>
      </div>
    </section>` : `
    <section class="hero">
      <div class="hero-copy">
        <div class="hero-eyebrow">ReLauncher Creative Hub</div>
        <h2>すべてのアプリを、ひとつに。</h2>
        <p>インストール済みアプリの管理、アップデート、素早い起動をひとつの場所で。</p>
        <button class="button primary" id="browse-apps">アプリを探す</button>
      </div>
    </section>`;

  homeView.innerHTML = `
    ${heroHtml}
    <section>
      <div class="section-heading">
        <h2>すべてのアプリ</h2>
        <button data-go-apps>すべて表示</button>
      </div>
      <div class="app-grid">${recent.length ? recent.map(appCard).join("") : '<div class="app-meta">アプリがありません。</div>'}</div>
    </section>
  `;
  const heroBtn = $("hero-action") || $("browse-apps");
  if (heroBtn) heroBtn.onclick = () => featured ? onAction(featured) : navigate("apps");
  const goApps = homeView.querySelector("[data-go-apps]");
  if (goApps) goApps.onclick = () => navigate("apps");
  bindCards(homeView);
}

function renderCatalog() {
  const categories = ["すべて", ...new Set(state.apps.map((app) => app.category || "General"))];
  const items = filteredApps();
  catalogView.innerHTML = `
    <div class="catalog-toolbar">
      ${categories.map((category) => `
        <button class="filter-button ${category === state.category ? "active" : ""}" data-category="${escapeHtml(category)}">${escapeHtml(category)}</button>
      `).join("")}
      <span class="catalog-count">${items.length} 件</span>
    </div>
    <div class="catalog-grid">${items.length ? items.map(appCard).join("") : '<div class="app-meta">該当するアプリはありません。</div>'}</div>
  `;
  catalogView.querySelectorAll("[data-category]").forEach((button) => {
    button.onclick = () => {
      state.category = button.dataset.category;
      renderCatalog();
    };
  });
  bindCards(catalogView);
}

function bindCards(root) {
  root.querySelectorAll(".app-card").forEach((card) => {
    const app = state.apps.find((item) => item.id === card.dataset.id);
    card.onclick = (event) => {
      if (!event.target.closest(".card-action") && !event.target.closest(".card-fav")) openDetail(app);
    };
    card.querySelector(".card-fav").onclick = (event) => {
      event.stopPropagation();
      toggleFavorite(app);
    };
    card.querySelector(".card-menu").onclick = (event) => {
      event.stopPropagation();
      openDetail(app);
    };
    card.querySelector(".card-action").onclick = (event) => {
      event.stopPropagation();
      onAction(app);
    };
  });
}

function navigate(view) {
  state.view = view;
  document.querySelectorAll(".nav-item[data-view]").forEach((item) => {
    item.classList.toggle("active", item.dataset.view === view);
  });
  const titles = { home: "ホーム", apps: "すべてのアプリ", favorites: "お気に入り", installed: "インストール済み", updates: "アップデート" };
  $("page-title").textContent = titles[view];
  homeView.hidden = view !== "home";
  catalogView.hidden = view === "home";
  if (view === "home") renderHome();
  else renderCatalog();
  document.querySelector(".sidebar").classList.remove("open");
}

function openDetail(app) {
  state.selectedId = app.id;
  const status = appStatus(app);
  $("detail-content").innerHTML = `
    <div class="detail-header">
      ${app.icon
        ? `<div class="app-icon"><img src="${escapeHtml(app.icon)}" alt=""></div>`
        : `<div class="app-icon" style="background:${iconColor(app.id)}">${escapeHtml((app.name.match(/[a-z0-9]/i) || ["R"])[0].toUpperCase())}</div>`}
      <div><h2>${escapeHtml(app.name)}</h2><p>${escapeHtml(app.category || "General")}</p></div>
    </div>
    <p class="detail-description">${escapeHtml(app.description || "このアプリの説明はまだ登録されていません。")}</p>
    <div class="detail-actions">
      <button class="button ${status === "none" ? "primary" : "secondary"}" id="detail-main">${actionLabel(app)}</button>
      <button class="button secondary" id="detail-fav">${isFavorite(app) ? "★ お気に入り" : "☆ お気に入り"}</button>
      ${status !== "none" ? '<button class="button secondary" id="detail-folder">保存先</button><button class="button secondary" id="detail-uninstall">アンインストール</button>' : ""}
    </div>
    <div class="detail-info">
      <div><span>バージョン</span><strong>${escapeHtml(effectiveVersion(app))}</strong></div>
      <div><span>状態</span><strong>${status === "none" ? "未インストール" : status === "update" ? "アップデートあり" : "インストール済み"}</strong></div>
      <div><span>種類</span><strong>${escapeHtml((app.type || "zip").toUpperCase())}</strong></div>
    </div>
  `;
  $("detail-panel").classList.add("open");
  $("detail-panel").setAttribute("aria-hidden", "false");
  $("detail-main").onclick = () => onAction(app);
  $("detail-fav").onclick = () => toggleFavorite(app);
  if ($("detail-folder")) $("detail-folder").onclick = () => openFolder(app);
  if ($("detail-uninstall")) {
    const btn = $("detail-uninstall");
    btn.onclick = async () => {
      if (btn.dataset.confirm !== "1") {
        btn.dataset.confirm = "1";
        btn.textContent = "本当に削除？";
        setTimeout(() => { if (btn.dataset.confirm === "1") { btn.dataset.confirm = ""; btn.textContent = "アンインストール"; } }, 3000);
        return;
      }
      await uninstall(app);
    };
  }
}

function closeDetail() {
  $("detail-panel").classList.remove("open");
  $("detail-panel").setAttribute("aria-hidden", "true");
}

async function onAction(app) {
  if (state.busy) return;
  if (appStatus(app) !== "none") {
    if (appStatus(app) === "update") await install(app);
    else await launch(app);
  } else {
    await install(app);
  }
}

async function install(app) {
  state.busy = true;
  state.busyId = app.id;
  window.__busyId = app.id;
  $("status-progress").classList.add("show");
  $("progress").style.width = "0%";
  setStatus(`${app.name} をダウンロードしています…`);
  renderCurrent();

  let unlisten = async () => {};
  try {
    unlisten = await listen("dl-progress", (event) => {
    const p = event.payload;
    if (p.id !== app.id) return;
    if (p.stage === "install") {
      $("progress").style.width = "100%";
      setStatus(`${app.name} をインストールしています…`);
      return;
    }
    if (p.total > 0) {
      const percent = Math.min(99, Math.round((p.received / p.total) * 100));
      $("progress").style.width = percent + "%";
      setStatus(`${app.name} をダウンロードしています… ${percent}%`);
    } else if (typeof p.frac === "number") {
      const percent = Math.round(p.frac * 100);
      $("progress").style.width = percent + "%";
      setStatus(`${app.name} をダウンロードしています… ${percent}%`);
    } else {
      const mb = (p.received / 1048576).toFixed(1);
      setStatus(`${app.name} をダウンロードしています… ${mb} MB`);
    }
    });
  } catch {}

  try {
    await invoke("install_app", { entry: app });
    state.installed = await invoke("get_installed");
    setStatus(`${app.name} をインストールしました`);
  } catch (error) {
    setStatus(`インストールに失敗しました: ${error}`);
  } finally {
    unlisten();
    state.busy = false;
    state.busyId = null;
    $("status-progress").classList.remove("show");
    renderCurrent();
  }
}

async function launch(app) {
  try {
    await invoke("launch_app", { id: app.id, args: app.args || "" });
    setStatus(`${app.name} を起動しました`);
  } catch (error) {
    setStatus(String(error));
  }
}

async function uninstall(app) {
  state.busy = true;
  setStatus(`${app.name} をアンインストールしています…`);
  try {
    await invoke("uninstall_app", { id: app.id });
    state.installed = await invoke("get_installed");
    setStatus(`${app.name} をアンインストールしました`);
  } catch (error) {
    setStatus(`アンインストールに失敗しました: ${error}`);
  } finally {
    state.busy = false;
    renderCurrent();
  }
}

async function openFolder(app) {
  try {
    await invoke("open_folder", { id: app.id });
  } catch (error) {
    setStatus(String(error));
  }
}

function notifItems() {
  return state.apps.filter((app) => appStatus(app) === "update");
}

function renderNotifs() {
  const list = $("notif-list");
  const items = notifItems();
  if (!items.length) {
    list.innerHTML = '<div class="notif-empty">通知はありません</div>';
    return;
  }
  list.innerHTML = items.map((app) => `
    <div class="notif-item" data-id="${escapeHtml(app.id)}">
      <div style="flex:1;min-width:0">
        <div class="notif-name">${escapeHtml(app.name)}</div>
        <div class="notif-sub">v${escapeHtml(effectiveVersion(app))} が利用可能</div>
      </div>
      <button class="notif-action" ${state.busy ? "disabled" : ""}>更新</button>
    </div>`).join("");
  list.querySelectorAll(".notif-item").forEach((el) => {
    const app = state.apps.find((a) => a.id === el.dataset.id);
    el.querySelector(".notif-action").onclick = async (event) => {
      event.stopPropagation();
      closeNotifs();
      await install(app);
    };
  });
}

function openNotifs() {
  renderNotifs();
  $("notif-panel").hidden = false;
}

function closeNotifs() {
  $("notif-panel").hidden = true;
}

function toggleNotifs() {
  if ($("notif-panel").hidden) openNotifs();
  else closeNotifs();
}

function launcherSettings() {
  try {
    return JSON.parse(localStorage.getItem("relauncher-settings") || "{}");
  } catch {
    return {};
  }
}

async function refreshUpdates() {
  try {
    const results = await invoke("check_updates", { apps: state.apps });
    state.updates = {};
    for (const item of results || []) state.updates[item.id] = item;
    updateCount();
    renderCurrent();
    return results || [];
  } catch {
    return [];
  }
}

async function maybeAutoUpdate(results) {
  if (launcherSettings().autoUpdate === false) return;
  const pending = (results || []).filter((item) => item.updateAvailable);
  for (const item of pending) {
    const app = state.apps.find((a) => a.id === item.id);
    if (!app || state.busy) continue;
    setStatus(`${app.name} v${item.latestVersion} に自動更新しています…`);
    await install(app);
  }
}

function updateCount() {
  const count = state.apps.filter((app) => appStatus(app) === "update").length;
  $("update-badge").textContent = String(count);
  $("update-badge").hidden = count === 0;
  const dot = document.querySelector("#notifications .notification-dot");
  if (dot) dot.hidden = count === 0;
  if (!$("notif-panel").hidden) renderNotifs();
}

function renderCurrent() {
  updateCount();
  if (state.view === "home") renderHome();
  else renderCatalog();
  if ($("detail-panel").classList.contains("open")) {
    const app = state.apps.find((item) => item.id === state.selectedId);
    if (app) openDetail(app);
  }
}

async function init() {
  setStatus("カタログを読み込み中…");
  try {
    state.apps = await invoke("load_catalog");
    state.installed = await invoke("get_installed");
    state.apps.sort((a, b) => a.name.localeCompare(b.name));
    updateCount();
    renderHome();
    renderCatalog();
    setStatus(`${state.apps.length} 件のアプリ`);
    const updates = await refreshUpdates();
    await maybeAutoUpdate(updates);
  } catch (error) {
    setStatus(`カタログエラー: ${error}`);
  }
}

document.querySelectorAll(".nav-item[data-view]").forEach((item) => {
  item.onclick = () => navigate(item.dataset.view);
});
document.querySelector('[data-action="refresh"]').onclick = init;
document.querySelector('[data-action="settings"]').onclick = () => {
  $("settings-modal").hidden = false;
};
document.querySelectorAll("[data-close-settings]").forEach((button) => {
  button.onclick = () => { $("settings-modal").hidden = true; };
});
$("save-settings").onclick = () => {
  localStorage.setItem("relauncher-settings", JSON.stringify({
    autoUpdate: $("auto-update").checked,
    notifications: $("notifications-setting").checked
  }));
  $("settings-modal").hidden = true;
  setStatus("設定を保存しました");
};
$("detail-close").onclick = closeDetail;
$("mobile-menu").onclick = () => document.querySelector(".sidebar").classList.toggle("open");
$("notifications").onclick = (event) => {
  event.stopPropagation();
  toggleNotifs();
};
document.addEventListener("click", (event) => {
  if (!event.target.closest("#notif-panel") && !event.target.closest("#notifications")) {
    closeNotifs();
  }
});
$("search").addEventListener("input", (event) => {
  state.query = event.target.value;
  if (state.view === "home") navigate("apps");
  else renderCatalog();
});
document.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    $("search").focus();
  }
  if (event.key === "Escape") {
    closeDetail();
    closeNotifs();
    $("settings-modal").hidden = true;
  }
});

if (isTauri) {
  listen("self-update", (event) => {
    const p = event.payload || {};
    if (p.stage === "install") {
      setStatus(`ReLauncher v${p.version} をインストールしています… 完了後に自動で再起動します`);
    } else if (p.stage === "error") {
      setStatus("自己アップデートに失敗しました");
    }
  });
}

init();
})();
