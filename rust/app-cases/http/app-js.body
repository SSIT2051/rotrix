/* Rotrix renderer (vanilla, no build step). Talks to the Rust server over the
   same RPC channels Motrix's renderer used: POST /rpc/query/:channel and
   POST /rpc/command/:channel, with events on /rpc/events. */
(() => {
  "use strict";

  const boot = window.__ROTRIX__ || {};
  const labels = boot.labels || {};
  const unitSystem = boot.unitSystem || "decimal";
  const text = (key, fallback) => labels[key] || fallback || key;

  // ---------- formatting (mirrors rotrix-core::format) ----------
  const UNITS = {
    decimal: ["B", "KB", "MB", "GB", "TB", "PB", "EB"],
    binary: ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"],
  };
  function formatBytes(value, decimals = 2, system = unitSystem) {
    let bytes = Number(value);
    if (!Number.isFinite(bytes) || bytes <= 0) bytes = 0;
    bytes = Math.floor(bytes);
    const units = UNITS[system] || UNITS.decimal;
    const base = system === "binary" ? 1024 : 1000;
    let index = 0;
    let size = 1;
    while (index < units.length - 1 && bytes >= size * base) {
      index += 1;
      size *= base;
    }
    if (index === 0) return `${bytes} B`;
    const scale = 10 ** decimals;
    let rounded = Math.round((bytes * scale) / size);
    if (rounded >= base * scale && index < units.length - 1) {
      index += 1;
      size *= base;
      rounded = Math.round((bytes * scale) / size);
    }
    if (decimals === 0) return `${rounded} ${units[index]}`;
    const whole = Math.floor(rounded / scale);
    const fraction = String(rounded % scale).padStart(decimals, "0");
    return `${whole}.${fraction} ${units[index]}`;
  }
  const formatSpeed = (bytes) => `${formatBytes(bytes, 1)}/s`;
  function formatEta(seconds) {
    if (!seconds || seconds < 1) return "--";
    const s = Math.floor(seconds);
    if (s < 60) return `${s}s`;
    if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
    if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
    return `${Math.floor(s / 86400)}d ${Math.floor((s % 86400) / 3600)}h`;
  }
  const pct = (task) => `${Math.min(100, Math.max(0, (task.progress || 0) * 100)).toFixed(1)}%`;

  // ---------- RPC ----------
  async function call(kind, channel, args) {
    const response = await fetch(`/rpc/${kind}/${encodeURIComponent(channel)}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ args: args || [] }),
    });
    const payload = await response.json().catch(() => ({}));
    if (!response.ok) {
      throw new Error(payload.error || payload.message || `HTTP ${response.status}`);
    }
    // Handlers may answer with the shared envelope or a bare value.
    if (payload && typeof payload === "object" && "ok" in payload) {
      if (!payload.ok) throw new Error((payload.error && (payload.error.message || payload.error.code)) || "rpc failed");
      return payload.value;
    }
    return payload;
  }
  const query = (channel, ...args) => call("query", channel, args);
  const command = (channel, ...args) => call("command", channel, args);

  // ---------- toasts ----------
  function toast(message, kind) {
    let stack = document.querySelector(".toast-stack");
    if (!stack) {
      stack = document.createElement("div");
      stack.className = "toast-stack";
      document.body.appendChild(stack);
    }
    const el = document.createElement("div");
    el.className = `toast${kind === "error" ? " error" : ""}`;
    el.textContent = message;
    stack.appendChild(el);
    setTimeout(() => el.remove(), 5200);
  }
  const fail = (error) => toast(error && error.message ? error.message : String(error), "error");

  // ---------- task rendering ----------
  const ICONS = {
    download: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m0 0 4-4m-4 4-4-4M4 21h16"/></svg>',
    bt: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="6" r="2.2"/><circle cx="6" cy="18" r="2.2"/><circle cx="18" cy="18" r="2.2"/><path d="M12 8.2v4m0 0-4.7 4M12 12.2l4.7 4"/></svg>',
    done: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m4.5 12.5 5 5 10-11"/></svg>',
    failed: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 8v5m0 3h.01M10.3 3.9 2.6 17a2 2 0 0 0 1.7 3h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/></svg>',
  };

  const STATUS = {
    queued: ["queued", ""],
    fetching_metadata: ["fetching metadata", "active"],
    metadata_ready: ["ready", "active"],
    downloading: ["downloading", "active"],
    finalizing: ["finalizing", "active"],
    seeding: ["seeding", "active"],
    paused: ["paused", "paused"],
    completed: ["completed", "done"],
    error: ["error", "failed"],
    removed: ["removed", ""],
  };

  function taskIcon(task) {
    if (task.status === "error") return ["failed", ICONS.failed];
    if (task.status === "completed") return ["done", ICONS.done];
    if (task.kind === "bt" || task.type === "bt" || task.type === "magnet") return ["bt", ICONS.bt];
    return ["", ICONS.download];
  }

  function taskRow(task) {
    const row = document.createElement("div");
    row.className = "task";
    row.dataset.taskId = task.id;
    row.innerHTML = renderTaskInner(task);
    return row;
  }

  function renderTaskInner(task) {
    const [iconClass, icon] = taskIcon(task);
    const [label, badgeClass] = STATUS[task.status] || [task.status, ""];
    const barClass = task.status === "completed" ? " done" : task.status === "error" ? " failed" : "";
    const active = ["downloading", "seeding", "finalizing"].includes(task.status);
    const paused = task.status === "paused";
    const terminal = ["completed", "error"].includes(task.status);
    const size = task.totalBytes
      ? `${formatBytes(task.downloadedBytes)} / ${formatBytes(task.totalBytes)}`
      : formatBytes(task.downloadedBytes);
    const meta = [
      `<span>${size}</span>`,
      active ? `<span><strong>${formatSpeed(task.downloadSpeed)}</strong></span>` : "",
      active ? `<span>${formatEta(task.etaSeconds)} ${text("left", "left")}</span>` : "",
      active && task.connections ? `<span>${task.connections} ${text("connections", "connections")}</span>` : "",
      task.errorMessage ? `<span title="${escapeAttr(task.errorMessage)}">${truncate(task.errorMessage, 70)}</span>` : "",
    ]
      .filter(Boolean)
      .join("");
    return `
      <div class="task-icon ${iconClass}">${icon}</div>
      <div class="task-main">
        <div class="task-title">
          <span class="task-name" title="${escapeAttr(task.filename || task.name)}">${escapeHtml(task.filename || task.name)}</span>
          <span class="badge ${badgeClass}">${label}</span>
        </div>
        <div class="progress${barClass}"><span style="width:${pct(task)}"></span></div>
        <div class="task-meta">${meta}</div>
      </div>
      <div class="task-actions">
        ${
          terminal
            ? `<button class="btn icon ghost" data-action="open" title="${text("open", "Open")}">${ICONS.download}</button>`
            : paused
              ? `<button class="btn icon ghost" data-action="resume" title="${text("resume", "Resume")}">▶</button>`
              : `<button class="btn icon ghost" data-action="pause" title="${text("pause", "Pause")}">❚❚</button>`
        }
        <button class="btn icon ghost" data-action="remove" title="${text("remove", "Remove")}">✕</button>
      </div>`;
  }

  function escapeHtml(value) {
    return String(value == null ? "" : value).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }
  const escapeAttr = escapeHtml;
  const truncate = (value, n) => (value.length > n ? `${value.slice(0, n - 1)}…` : value);

  function upsertTask(task) {
    const list = document.querySelector("[data-task-list]");
    if (!list) return;
    const existing = list.querySelector(`[data-task-id="${task.id}"]`);
    if (task.status === "removed") {
      existing?.remove();
      updateEmptyState();
      return;
    }
    if (existing) {
      existing.innerHTML = renderTaskInner(task);
    } else if (matchesFilter(task)) {
      list.prepend(taskRow(task));
    }
    updateEmptyState();
  }

  let currentFilter = "all";
  let currentSearch = "";
  function matchesFilter(task) {
    const status = task.status;
    const filterOk =
      currentFilter === "all" ||
      (currentFilter === "active" && ["queued", "fetching_metadata", "metadata_ready", "downloading", "finalizing", "seeding"].includes(status)) ||
      (currentFilter === "completed" && status === "completed") ||
      (currentFilter === "error" && status === "error");
    if (!filterOk) return false;
    if (!currentSearch) return true;
    const haystack = `${task.name || ""} ${task.filename || ""} ${(task.uris || []).join(" ")}`.toLowerCase();
    return haystack.includes(currentSearch);
  }

  function updateEmptyState() {
    const list = document.querySelector("[data-task-list]");
    const empty = document.querySelector("[data-empty]");
    if (!list || !empty) return;
    const hasRows = list.querySelector(".task") !== null;
    empty.style.display = hasRows ? "none" : "";
  }

  async function refreshTasks() {
    if (!document.querySelector("[data-task-list]")) return;
    try {
      const tasks = await query("query:listTasks", { filter: currentFilter, search: currentSearch });
      const list = document.querySelector("[data-task-list]");
      list.innerHTML = "";
      for (const task of tasks) list.appendChild(taskRow(task));
      updateEmptyState();
    } catch (error) {
      fail(error);
    }
  }

  // ---------- stats ----------
  function renderStats(stats) {
    const set = (name, value) => {
      const el = document.querySelector(`[data-stat="${name}"]`);
      if (el) el.textContent = value;
    };
    set("down", formatSpeed(stats.totalDownloadSpeed || 0));
    set("up", formatSpeed(stats.totalUploadSpeed || 0));
    set("active", stats.activeTasks || 0);
    set("waiting", stats.waitingTasks || 0);
    const badge = document.querySelector("[data-task-badge]");
    if (badge) {
      const active = stats.activeTasks || 0;
      badge.textContent = active;
      badge.style.display = active > 0 ? "" : "none";
    }
  }

  // ---------- events ----------
  let socket = null;
  let retry = 0;
  let pollTimer = null;

  function connect() {
    const scheme = location.protocol === "https:" ? "wss" : "ws";
    try {
      socket = new WebSocket(`${scheme}://${location.host}/rpc/events`);
    } catch {
      schedulePolling();
      return;
    }
    socket.onopen = () => {
      retry = 0;
      stopPolling();
      document.body.dataset.connected = "true";
    };
    socket.onmessage = (event) => {
      let message;
      try {
        message = JSON.parse(event.data);
      } catch {
        return;
      }
      handleEvent(message.channel, message.payload || message);
    };
    socket.onclose = () => {
      document.body.dataset.connected = "false";
      retry += 1;
      if (retry > 2) schedulePolling();
      setTimeout(connect, Math.min(8000, 500 * 2 ** retry));
    };
    socket.onerror = () => socket && socket.close();
  }

  function handleEvent(channel, payload) {
    switch (channel) {
      case "event:taskUpdated":
        if (payload.task) upsertTask(payload.task);
        break;
      case "event:statsUpdated":
        if (payload.stats) renderStats(payload.stats);
        break;
      case "event:notificationAdded":
        if (payload.notification) {
          toast(`${payload.notification.title}: ${payload.notification.body}`, payload.notification.level === "error" ? "error" : "");
          bumpUnread();
        }
        break;
      case "event:engineStateChanged":
        if (payload.status) renderEngine(payload.status);
        break;
      case "event:speedLimitChanged":
        if (payload.effective) {
          const el = document.querySelector('[data-stat="limit"]');
          if (el) el.textContent = payload.effective.download > 0 ? formatSpeed(payload.effective.download) : text("unlimited", "Unlimited");
        }
        break;
      case "event:settingsChanged":
        if (payload.settings) applyTheme(payload.settings.app.theme);
        break;
      default:
        break;
    }
  }

  function bumpUnread() {
    const badge = document.querySelector("[data-notification-badge]");
    if (!badge) return;
    const next = Number(badge.textContent || 0) + 1;
    badge.textContent = next;
    badge.style.display = next > 0 ? "" : "none";
  }

  function schedulePolling() {
    if (pollTimer) return;
    pollTimer = setInterval(async () => {
      try {
        renderStats(await query("query:getStats"));
        await refreshTasks();
        const status = await query("query:getEngineStatus");
        renderEngine(status);
      } catch {
        /* server may be restarting */
      }
    }, 2000);
  }
  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function renderEngine(status) {
    const dot = document.querySelector("[data-engine-dot]");
    if (dot) dot.className = `dot ${status.state === "ready" ? "ready" : status.state === "failed" ? "failed" : "starting"}`;
    const state = document.querySelector("[data-engine-state]");
    if (state) state.textContent = status.state;
    const backend = document.querySelector("[data-engine-backend]");
    if (backend) backend.textContent = status.backend;
    const version = document.querySelector("[data-engine-version]");
    if (version) version.textContent = status.version || "—";
  }

  function applyTheme(theme) {
    document.documentElement.dataset.theme = theme || "system";
  }

  // ---------- actions ----------
  async function taskAction(action, id) {
    try {
      if (action === "pause") await command("command:pauseTask", id);
      else if (action === "resume") await command("command:resumeTask", id);
      else if (action === "remove") await command("command:removeTask", id, false);
      else if (action === "open") toast(text("openingFile", "Opening the file location"));
      await refreshTasks();
    } catch (error) {
      fail(error);
    }
  }

  document.addEventListener("click", (event) => {
    const tab = event.target.closest("[data-tab]");
    if (tab) {
      currentFilter = tab.dataset.tab;
      document.querySelectorAll("[data-tab]").forEach((el) => el.classList.toggle("active", el === tab));
      window.history.replaceState(null, "", `?filter=${currentFilter}`);
      refreshTasks();
      return;
    }
    const actionButton = event.target.closest("[data-action]");
    if (actionButton) {
      const row = actionButton.closest("[data-task-id]");
      if (row) taskAction(actionButton.dataset.action, row.dataset.taskId);
      return;
    }
    const bulk = event.target.closest("[data-bulk]");
    if (bulk) {
      const run = async () => {
        try {
          if (bulk.dataset.bulk === "pauseAll") await command("command:pauseAllTasks");
          if (bulk.dataset.bulk === "resumeAll") await command("command:resumeAllTasks");
          if (bulk.dataset.bulk === "clear") await command("command:clearStoppedTasks");
          await refreshTasks();
        } catch (error) {
          fail(error);
        }
      };
      run();
    }
  });

  const search = document.querySelector("[data-search]");
  if (search) {
    let timer = null;
    search.addEventListener("input", () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        currentSearch = search.value.trim().toLowerCase();
        refreshTasks();
      }, 180);
    });
  }

  // ---------- add task ----------
  const dialog = document.querySelector("[data-add-dialog]");
  document.querySelectorAll("[data-open-add]").forEach((button) =>
    button.addEventListener("click", () => {
      dialog?.showModal();
      dialog?.querySelector("textarea")?.focus();
    }),
  );
  dialog?.querySelector("[data-cancel]")?.addEventListener("click", () => dialog.close());
  dialog?.querySelector("form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.currentTarget;
    const uris = form.uris.value.split(/\r?\n/).map((v) => v.trim()).filter(Boolean);
    if (uris.length === 0) return;
    const submit = form.querySelector('button[type="submit"]');
    submit.disabled = true;
    try {
      for (const uri of uris) {
        await command("command:createTask", { uris: [uri], saveDir: form.saveDir.value || undefined, filename: form.filename.value || undefined });
      }
      dialog.close();
      form.reset();
      toast(text("taskAdded", "Task added"));
      await refreshTasks();
    } catch (error) {
      fail(error);
    } finally {
      submit.disabled = false;
    }
  });

  // ---------- settings ----------
  const settingsForm = document.querySelector("[data-settings-form]");
  settingsForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.currentTarget;
    const data = Object.fromEntries(new FormData(form).entries());
    const patch = {
      engine: {
        backend: data.backend,
        maxConcurrentDownloads: Number(data.maxConcurrentDownloads),
        maxConnectionPerServer: Number(data.maxConnectionPerServer),
        split: Number(data.split),
        userAgent: data.userAgent,
        rpcPort: Number(data.rpcPort),
      },
      app: {
        theme: data.theme,
        language: data.language,
        byteUnitSystem: data.byteUnitSystem,
        defaultSaveDir: data.defaultSaveDir,
        notifyOnComplete: form.notifyOnComplete.checked,
        notifyOnError: form.notifyOnError.checked,
        autofillClipboardLinks: form.autofillClipboardLinks.checked,
        showDownloadProgress: form.showDownloadProgress.checked,
      },
      speedLimit: {
        base: { download: Number(data.baseDownload) * 1024, upload: Number(data.baseUpload) * 1024 },
      },
      media: {
        ytdlpEnabled: form.ytdlpEnabled.checked,
        ytdlpBinaryPath: data.ytdlpBinaryPath,
        ytdlpFormat: data.ytdlpFormat,
        ytdlpMaxHeight: data.ytdlpMaxHeight ? Number(data.ytdlpMaxHeight) : null,
        selectBeforeDownload: form.selectBeforeDownload.checked,
      },
    };
    try {
      const next = await command("command:updateSettings", patch);
      applyTheme(next.app.theme);
      toast(text("settingsSaved", "Settings saved"));
    } catch (error) {
      fail(error);
    }
  });

  // ---------- boot ----------
  applyTheme(boot.theme);
  if (boot.stats) renderStats(boot.stats);
  if (boot.engine) renderEngine(boot.engine);
  connect();
  if (document.querySelector("[data-task-list]")) refreshTasks();
  window.rotrix = { query, command, formatBytes, formatSpeed };
})();
