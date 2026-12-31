//! Minimal self-contained Web Dashboard HTML/CSS/JS for `holo-server`.

pub const DASHBOARD_HTML: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Holo Server</title>
<style>
  :root {
    --bg: #0c0e12; --card: #151922; --card2: #1b212d; --border: #262f40;
    --text: #edf2f7; --muted: #8b97ab; --accent: #38bdf8; --accent2: #0ea5e9;
    --ok: #34d399; --warn: #fbbf24; --err: #f87171;
  }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background: var(--bg); color: var(--text); line-height: 1.45; }
  .wrap { max-width: 1080px; margin: 0 auto; padding: 20px 16px 48px; }
  header { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 12px; margin-bottom: 18px; }
  .brand { display: flex; align-items: center; gap: 10px; }
  .brand h1 { margin: 0; font-size: 20px; font-weight: 700; letter-spacing: -0.02em; }
  .pill { font-size: 12px; padding: 3px 9px; border-radius: 999px; background: var(--card2); border: 1px solid var(--border); color: var(--muted); }
  .pill.ok { color: var(--ok); border-color: rgba(52,211,153,.35); }
  .pill.warn { color: var(--warn); border-color: rgba(251,191,36,.35); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  button, .btn {
    background: var(--card2); color: var(--text); border: 1px solid var(--border);
    padding: 8px 13px; border-radius: 9px; font-size: 13px; font-weight: 600;
    cursor: pointer; text-decoration: none; display: inline-flex; align-items: center; gap: 6px;
  }
  button:hover, .btn:hover { border-color: var(--accent); }
  button.primary { background: var(--accent2); border-color: var(--accent); color: #06131c; }
  button.primary:hover { background: var(--accent); }
  button:disabled { opacity: .5; cursor: not-allowed; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: 12px; margin-bottom: 16px; }
  .card { background: var(--card); border: 1px solid var(--border); border-radius: 14px; padding: 15px 16px; margin-bottom: 16px; }
  .grid .card { margin-bottom: 0; }
  .card h2 { margin: 0 0 10px; font-size: 14px; font-weight: 700; color: var(--muted); text-transform: uppercase; letter-spacing: .04em; }
  .stat { font-size: 24px; font-weight: 700; margin: 2px 0 4px; }
  .sub { font-size: 12.5px; color: var(--muted); }
  .bar { height: 7px; border-radius: 999px; background: var(--card2); overflow: hidden; margin: 8px 0 4px; }
  .bar > span { display: block; height: 100%; background: linear-gradient(90deg, var(--accent2), var(--accent)); width: 0%; transition: width .25s; }
  .row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  @media (max-width: 760px) { .row { grid-template-columns: 1fr; } }
  .field { margin-bottom: 10px; }
  .field label { display: block; font-size: 12.5px; color: var(--muted); margin-bottom: 4px; }
  .field input[type="text"], .field input[type="number"], .field input[type="password"], .field select {
    width: 100%; padding: 8px 10px; border-radius: 8px; border: 1px solid var(--border);
    background: var(--bg); color: var(--text); font-size: 13.5px;
  }
  .toggle { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 7px 0; border-bottom: 1px solid rgba(255,255,255,.04); }
  .toggle:last-child { border-bottom: 0; }
  .toggle span { font-size: 13.5px; }
  .toggle small { display: block; font-size: 11.5px; color: var(--muted); }
  .toggle input[type="checkbox"] { width: 18px; height: 18px; accent-color: var(--accent); cursor: pointer; }
  .sec-title { font-size: 13px; font-weight: 700; color: var(--accent); margin: 14px 0 6px; }
  .sec-title:first-child { margin-top: 0; }
  .list { list-style: none; margin: 8px 0 0; padding: 0; }
  .list li { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 7px 0; border-bottom: 1px solid rgba(255,255,255,.05); font-size: 13px; }
  .list li:last-child { border-bottom: 0; }
  .logs { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; max-height: 240px; overflow: auto; background: var(--bg); border: 1px solid var(--border); border-radius: 10px; padding: 10px; }
  .logs .line { padding: 2px 0; color: #cbd5e1; }
  .logs .line.warn { color: var(--warn); }
  .logs .ts { color: var(--muted); margin-right: 8px; }
  .toast { position: fixed; right: 16px; bottom: 16px; background: var(--card2); border: 1px solid var(--accent); color: var(--text); padding: 10px 14px; border-radius: 10px; font-size: 13px; display: none; z-index: 20; max-width: 420px; }
  .auth-bar { display: none; background: rgba(251,191,36,.12); border: 1px solid rgba(251,191,36,.4); border-radius: 12px; padding: 12px 14px; margin-bottom: 16px; gap: 10px; align-items: center; flex-wrap: wrap; }
  .mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12.5px; }
  details summary { cursor: pointer; font-size: 13px; color: var(--muted); user-select: none; }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div class="brand">
      <h1>Holo Server</h1>
      <span id="verPill" class="pill">v0.4.8</span>
      <span id="taskPill" class="pill ok">Idle</span>
    </div>
    <div class="actions">
      <button class="primary" onclick="runAction('update')">Update &amp; Download Now</button>
      <button onclick="runAction('sync')">Sync Now</button>
      <button onclick="runAction('backup')">Create Backup</button>
      <button onclick="runAction('enforce-cap')">Clean Cap</button>
    </div>
  </header>

  <div id="authBar" class="auth-bar">
    <span>Admin key required for dashboard API:</span>
    <input id="adminInput" type="password" placeholder="Enter Admin Key" style="padding:7px 10px;border-radius:8px;border:1px solid var(--border);background:var(--bg);color:var(--text);">
    <button class="primary" onclick="saveAdminToken()">Unlock</button>
  </div>

  <div class="card">
    <h2>Setup Checklist</h2>
    <div id="checklist" class="grid" style="margin-bottom:0;"></div>
  </div>

  <div class="grid">
    <div class="card">
      <h2>Library</h2>
      <div class="stat" id="libStat">—</div>
      <div class="sub" id="libSub">Loading…</div>
    </div>
    <div class="card">
      <h2>Download Pool</h2>
      <div class="stat" id="dlStat">—</div>
      <div class="bar"><span id="dlBar"></span></div>
      <div class="sub" id="dlSub">—</div>
    </div>
    <div class="card">
      <h2>LAN Cache Sharing</h2>
      <div class="stat" id="lanStat">—</div>
      <div class="sub" id="lanSub">—</div>
    </div>
    <div class="card">
      <h2>Embedded holo-sync</h2>
      <div class="stat" id="syncStat">—</div>
      <div class="sub" id="syncSub">—</div>
    </div>
  </div>

  <div class="row">
    <div class="card">
      <h2>Backup &amp; Restore (.tachibk)</h2>
      <div class="sub" style="margin-bottom:10px;">
        Restore a Mihon / Aniyomi / Holo Manga backup onto this server, or download a fresh backup.
      </div>
      <div style="display:flex;flex-wrap:wrap;gap:8px;align-items:center;margin-bottom:12px;">
        <input id="restoreFile" type="file" accept=".tachibk,.proto.gz,.gz" style="font-size:12.5px;max-width:240px;">
        <button class="primary" onclick="uploadRestore()">Restore Backup</button>
        <a id="dlBackupBtn" class="btn" href="/api/backup/download">Download .tachibk</a>
        <a id="dlPrivBtn" class="btn" href="/api/backup/download?private=1" style="display:none;">Download Private</a>
      </div>
      <div class="sec-title">Saved Snapshots</div>
      <ul id="backupList" class="list"><li class="sub">No snapshots yet.</li></ul>
    </div>

    <div class="card">
      <h2>Quick Device Setup</h2>
      <div class="sub" style="margin-bottom:8px;">Scan this QR code in Holo Manga (<b>Settings → Data and storage → Sync &amp; cache → Scan setup QR</b>). Your private Sync Passphrase is never inside the QR.</div>
      <div style="display:flex;gap:14px;align-items:center;flex-wrap:wrap;margin-bottom:10px;">
        <div id="setupQrBox" style="width:136px;height:136px;background:#fff;border-radius:10px;padding:6px;flex:0 0 auto;"></div>
        <div style="flex:1 1 240px;min-width:200px;">
          <div class="field">
            <label>Setup link (URL + LAN fast-path + Access Key)</label>
            <div style="display:flex;gap:8px;">
              <input id="setupUriCopy" type="text" readonly class="mono">
              <button onclick="copyText('setupUriCopy')">Copy</button>
            </div>
          </div>
          <div class="field" style="margin-bottom:0;">
            <label>Built-in holo-sync URL (LAN)</label>
            <div style="display:flex;gap:8px;">
              <input id="syncUrlCopy" type="text" readonly class="mono">
              <button onclick="copyText('syncUrlCopy')">Copy</button>
            </div>
          </div>
        </div>
      </div>
      <div class="sub" style="margin-bottom:10px;">
        Use the <b>same Sync Passphrase</b> on your devices and below. Point Tailscale or Cloudflared ONLY at the sync-only port (<span class="mono">:8787</span>) so this dashboard stays LAN-only.
      </div>
      <details>
        <summary>Optional: Import Cloudflare cookies for a protected source</summary>
        <div style="margin-top:10px;">
          <div class="field"><label>Site URL</label><input id="ckUrl" type="text" placeholder="https://example.com"></div>
          <div class="field"><label>Cookie Header</label><input id="ckHeader" type="text" placeholder="cf_clearance=...; ..."></div>
          <div class="field"><label>User-Agent</label><input id="ckUa" type="text" placeholder="Mozilla/5.0 ..."></div>
          <button onclick="importCookies()">Import Cookies</button>
        </div>
      </details>
    </div>
  </div>

  <div class="card">
    <h2>Server Settings</h2>
    <div class="row">
      <div>
        <div class="sec-title">Sync &amp; LAN Cache</div>
        <div class="toggle">
          <div><span>Built-in holo-sync v1 server</span><small>Hosts E2EE sync on this server's HTTP port</small></div>
          <input id="cfgEmbeddedSync" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Allow new sync vaults</span><small>Disable after your own vault is created</small></div>
          <input id="cfgAllowVaults" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Share cache &amp; downloads on LAN</span><small>Serves covers, pages, chapters &amp; anime streams on :48221</small></div>
          <input id="cfgLanShare" type="checkbox">
        </div>
        <div class="field" style="margin-top:8px;">
          <label>Embedded E2EE Media Cache Backend</label>
          <div style="display:flex;gap:8px;">
            <select id="cfgCacheBackend" onchange="updateCacheUi()">
              <option value="none">None (Sync only)</option>
              <option value="disk">Local Disk E2EE (NAS folder + LRU caps)</option>
              <option value="s3">S3 / Cloudflare R2 (E2EE)</option>
            </select>
            <button type="button" onclick="testCache()">Test Cache</button>
          </div>
        </div>
        <div id="cacheDiskBox" style="display:none;padding:10px;border:1px solid var(--border);border-radius:10px;margin-bottom:10px;">
          <div class="field"><label>Local cache folder (blank = &lt;data&gt;/e2ee_cache)</label><input id="cfgE2eeDir" type="text" placeholder="/srv/holo/e2ee_cache"></div>
          <div class="row">
            <div class="field"><label>Covers &amp; manga cap (GB)</label><input id="cfgE2eeCapGb" type="number" min="1" step="1"></div>
            <div class="field"><label>HLS video cap (GB, separate pool)</label><input id="cfgHlsCapGb" type="number" min="1" step="1"></div>
          </div>
        </div>
        <div id="cacheS3Box" style="display:none;padding:10px;border:1px solid var(--border);border-radius:10px;margin-bottom:10px;">
          <div class="field"><label>S3 / R2 Endpoint</label><input id="cfgS3Ep" type="text" placeholder="https://<acct>.r2.cloudflarestorage.com"></div>
          <div class="row">
            <div class="field"><label>Bucket name</label><input id="cfgS3Bucket" type="text" placeholder="holo-sync-cache"></div>
            <div class="field"><label>Region</label><input id="cfgS3Region" type="text" placeholder="auto"></div>
          </div>
          <div class="row">
            <div class="field"><label>S3 Access Key <span id="secS3" class="pill"></span></label><input id="cfgS3Ak" type="password" placeholder="Leave blank to keep"></div>
            <div class="field"><label>S3 Secret Key</label><input id="cfgS3Sk" type="password" placeholder="Leave blank to keep"></div>
          </div>
        </div>
        <div class="toggle" id="hlsRow">
          <div><span>Cache anime HLS video segments (opt-in)</span><small id="hlsHint">Requires Local Disk or S3/R2 cache above. On R2, add a 3–7 day lifecycle rule on hls/ prefix.</small></div>
          <input id="cfgHlsCache" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>External holo-sync cloud cache</span><small id="extCacheHint">Uses external holo-sync URL below (disabled while blank)</small></div>
          <input id="cfgCloudCache" type="checkbox">
        </div>
        <div class="field" style="margin-top:8px;">
          <label>Remote Sync URL (optional Tailscale / Cloudflared → :8787 only)</label>
          <input id="cfgPublicSync" type="text" placeholder="http://100.x.y.z:8787 or https://sync.example.com">
        </div>
        <div class="field">
          <label>Sync-only port (keep dashboard LAN-only)</label>
          <input id="cfgExtraSyncBind" type="text" placeholder="0.0.0.0:8787">
        </div>
        <div class="field">
          <label>Device name (shown to LAN peers)</label>
          <input id="cfgName" type="text">
        </div>
        <div class="field">
          <label>External holo-sync URL (leave blank to use built-in sync)</label>
          <input id="cfgExtSync" type="text" placeholder="https://your-worker.workers.dev (optional)" oninput="updateCacheUi()">
        </div>
        <div class="field">
          <label>Sync Passphrase (&ge;12 chars, also unlocks LAN cache pairing) <span id="secPass" class="pill"></span></label>
          <input id="cfgPass" type="password" placeholder="Leave blank to keep existing">
        </div>
        <div class="field">
          <label>Embedded Sync Access Key (optional X-Holo-Access) <span id="secEmbKey" class="pill"></span></label>
          <input id="cfgEmbKey" type="password" placeholder="Leave blank to keep existing">
        </div>
        <div class="field">
          <label>Standalone LAN Cache Key (optional if no Sync passphrase) <span id="secLanKey" class="pill"></span></label>
          <input id="cfgLanKey" type="password" placeholder="Leave blank to keep existing">
        </div>
        <div class="field">
          <label>Dashboard Admin Key (optional) <span id="secAdmin" class="pill"></span></label>
          <input id="cfgAdmin" type="password" placeholder="Leave blank to keep existing">
        </div>
      </div>

      <div>
        <div class="sec-title">Auto-Update, Auto-Download &amp; Storage Cap</div>
        <div class="toggle">
          <div><span>Auto-download new manga chapters</span><small>Downloads newly released unread chapters for LAN reuse</small></div>
          <input id="cfgDlManga" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Auto-download new anime episodes</span><small>Downloads newly released unwatched episodes (MP4/HLS)</small></div>
          <input id="cfgDlAnime" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Auto-download new light novel chapters</span><small>Downloads novel text and inline illustrations for offline reading</small></div>
          <input id="cfgDlNovel" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Auto-delete read / watched downloads</span><small>Frees space once a chapter or episode is finished via Sync</small></div>
          <input id="cfgDelRead" type="checkbox">
        </div>
        <div class="toggle">
          <div><span>Include Private Vault (optional)</span><small>Off by default — excludes private titles from sync, updates, backups &amp; LAN</small></div>
          <input id="cfgPrivate" type="checkbox">
        </div>
        <div class="row" style="margin-top:8px;">
          <div class="field"><label>Download storage cap (MB, 0 = unlimited)</label><input id="cfgDlCap" type="number" min="0" step="256"></div>
          <div class="field"><label>Max downloads per update</label><input id="cfgMaxDl" type="number" min="1" max="500"></div>
        </div>
        <div class="row">
          <div class="field"><label>Update interval (minutes, 0 = manual)</label><input id="cfgUpdMin" type="number" min="0"></div>
          <div class="field"><label>Sync interval (minutes, 0 = manual)</label><input id="cfgSyncMin" type="number" min="0"></div>
        </div>
        <div class="row">
          <div class="field"><label>Auto-backup interval (hours, 0 = off)</label><input id="cfgBakHrs" type="number" min="0"></div>
          <div class="field"><label>Backups to keep</label><input id="cfgBakKeep" type="number" min="1" max="60"></div>
        </div>
        <div class="row">
          <div class="field"><label>Cache pool cap (MB, 0 = unlimited)</label><input id="cfgCacheMb" type="number" min="0" step="128"></div>
          <div class="field"><label>Anime download quality</label>
            <select id="cfgAnimeQ">
              <option value="1080p">1080p</option>
              <option value="720p">720p</option>
              <option value="best">Best</option>
              <option value="480p">480p</option>
            </select>
          </div>
        </div>
      </div>
    </div>
    <div style="margin-top:12px;display:flex;justify-content:flex-end;">
      <button class="primary" onclick="saveSettings()">Save Settings</button>
    </div>
  </div>

  <div class="card">
    <h2>Recent Activity</h2>
    <div id="logs" class="logs">Loading…</div>
  </div>
</div>
<div id="toast" class="toast"></div>

<script>
let hydrated = false;
let lastStatus = null;

function adminToken() { return sessionStorage.getItem('holo_admin') || ''; }
function authHeaders(extra) {
  const h = Object.assign({}, extra || {});
  const t = adminToken();
  if (t) h['X-Holo-Admin'] = t;
  return h;
}
function saveAdminToken() {
  sessionStorage.setItem('holo_admin', document.getElementById('adminInput').value.trim());
  document.getElementById('authBar').style.display = 'none';
  hydrated = false;
  refresh();
}
function toast(msg) {
  const el = document.getElementById('toast');
  el.textContent = msg;
  el.style.display = 'block';
  clearTimeout(window._t);
  window._t = setTimeout(() => el.style.display = 'none', 4000);
}
function fmtBytes(n) {
  if (!n) return '0 B';
  const u = ['B','KB','MB','GB','TB'];
  let i = 0, v = n;
  while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
  return (v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)) + ' ' + u[i];
}
function fmtTime(ms) {
  if (!ms) return 'Never';
  return new Date(ms).toLocaleTimeString([], {hour:'2-digit', minute:'2-digit', second:'2-digit'});
}
function copyText(id) {
  const el = document.getElementById(id);
  el.select();
  navigator.clipboard?.writeText(el.value).catch(() => document.execCommand('copy'));
  toast('Copied to clipboard');
}

async function api(path, opts) {
  const res = await fetch(path, Object.assign({}, opts || {}, { headers: authHeaders((opts||{}).headers) }));
  if (res.status === 401 || res.status === 403) {
    document.getElementById('authBar').style.display = 'flex';
    throw new Error('Admin key required');
  }
  const text = await res.text();
  let data = {};
  try { data = JSON.parse(text); } catch { data = { error: text }; }
  if (!res.ok) throw new Error(data.error || ('HTTP ' + res.status));
  return data;
}

function updateCacheUi() {
  const mode = document.getElementById('cfgCacheBackend').value;
  document.getElementById('cacheDiskBox').style.display = mode === 'disk' ? 'block' : 'none';
  document.getElementById('cacheS3Box').style.display = mode === 's3' ? 'block' : 'none';
  const hls = document.getElementById('cfgHlsCache');
  hls.disabled = mode === 'none';
  if (mode === 'none') hls.checked = false;
  document.getElementById('hlsHint').textContent = mode === 'none'
    ? 'Disabled — select Local Disk or S3 / R2 above to unlock HLS caching.'
    : mode === 's3'
      ? 'On R2/S3, add a 3–7 day lifecycle expiry rule on the hls/ prefix to stay inside free storage.'
      : 'Separate LRU pool on NAS disk. Active over Wi-Fi & Tailscale (auto-bypassed on public Cloudflare Tunnel).';
  const extUrl = document.getElementById('cfgExtSync').value.trim();
  const extCc = document.getElementById('cfgCloudCache');
  extCc.disabled = !extUrl;
  if (!extUrl) extCc.checked = false;
  document.getElementById('extCacheHint').textContent = extUrl
    ? 'Populates E2EE covers & pages on your external holo-sync server.'
    : 'Disabled — enter an external holo-sync URL below first.';
}

async function testCache() {
  try {
    const r = await api('/api/cache/test', { method: 'POST' });
    toast('OK: ' + r.message);
  } catch (e) { toast('Cache test failed: ' + e.message); }
}

function hydrateForm(s) {
  const c = s.config;
  document.getElementById('cfgEmbeddedSync').checked = !!c.embedded_sync_enabled;
  document.getElementById('cfgAllowVaults').checked = !!c.embedded_sync_allow_new_vaults;
  document.getElementById('cfgLanShare').checked = !!c.lan_cache_share;
  document.getElementById('cfgCacheBackend').value = c.cache_backend || 'none';
  document.getElementById('cfgE2eeDir').value = c.e2ee_cache_dir || '';
  document.getElementById('cfgE2eeCapGb').value = Math.max(1, Math.round((c.e2ee_cache_cap_mb ?? 5120) / 1024));
  document.getElementById('cfgHlsCapGb').value = Math.max(1, Math.round((c.hls_cache_cap_mb ?? 20480) / 1024));
  document.getElementById('cfgHlsCache').checked = !!c.hls_cache_enabled;
  document.getElementById('cfgS3Ep').value = c.s3_endpoint || '';
  document.getElementById('cfgS3Bucket').value = c.s3_bucket || '';
  document.getElementById('cfgS3Region').value = c.s3_region || 'auto';
  document.getElementById('cfgCloudCache').checked = !!c.cloud_cache_enabled;
  document.getElementById('cfgPublicSync').value = c.public_sync_url || '';
  document.getElementById('cfgExtraSyncBind').value = c.extra_sync_bind || '';
  document.getElementById('cfgName').value = c.device_name || '';
  document.getElementById('cfgExtSync').value = c.external_sync_url || '';
  updateCacheUi();
  document.getElementById('cfgDlManga').checked = !!c.auto_download_manga;
  document.getElementById('cfgDlAnime').checked = !!c.auto_download_anime;
  document.getElementById('cfgDlNovel').checked = c.auto_download_novel !== false;
  document.getElementById('cfgDelRead').checked = !!c.delete_read_downloads;
  document.getElementById('cfgPrivate').checked = !!c.include_private;
  document.getElementById('cfgDlCap').value = c.download_cap_mb ?? 10240;
  document.getElementById('cfgMaxDl').value = c.max_downloads_per_update ?? 20;
  document.getElementById('cfgUpdMin').value = c.update_interval_mins ?? 60;
  document.getElementById('cfgSyncMin').value = c.sync_interval_mins ?? 5;
  document.getElementById('cfgBakHrs').value = c.auto_backup_hours ?? 24;
  document.getElementById('cfgBakKeep').value = c.auto_backup_keep ?? 7;
  document.getElementById('cfgCacheMb').value = c.cache_pool_mb ?? 1024;
  document.getElementById('cfgAnimeQ').value = c.anime_quality || '1080p';
}

function render(s) {
  lastStatus = s;
  document.getElementById('verPill').textContent = 'v' + s.version;
  const cl = document.getElementById('checklist');
  cl.innerHTML = (s.setup_checklist || []).map(it =>
    '<div style="background:var(--card2);border:1px solid var(--border);border-radius:10px;padding:10px 12px;">' +
    '<div style="display:flex;align-items:center;justify-content:space-between;gap:8px;margin-bottom:3px;">' +
    '<b style="font-size:13px;">' + it.label + '</b>' +
    '<span class="pill ' + (it.ok ? 'ok' : 'warn') + '">' + (it.ok ? 'Ready' : 'Pending') + '</span></div>' +
    '<div class="sub">' + String(it.detail || '').replace(/</g,'&lt;') + '</div></div>'
  ).join('');
  document.getElementById('setupUriCopy').value = s.setup_uri || '';
  document.getElementById('setupQrBox').innerHTML = s.setup_qr_svg || '';
  document.getElementById('secS3').textContent = s.secrets.s3_keys_set ? 'Set' : 'Not set';
  const tp = document.getElementById('taskPill');
  if (s.runtime.updating || s.runtime.syncing) {
    tp.textContent = s.runtime.current_task || 'Working…';
    tp.className = 'pill warn';
  } else {
    tp.textContent = 'Idle';
    tp.className = 'pill ok';
  }

  const privTotal = s.library.private_manga_count + s.library.private_anime_count;
  document.getElementById('libStat').textContent = (s.library.manga_count + s.library.anime_count) + ' titles';
  document.getElementById('libSub').textContent =
    s.library.manga_count + ' manga · ' + s.library.anime_count + ' anime · ' +
    s.library.installed_extensions + ' ext · ' + s.library.downloaded_chapters + ' downloaded' +
    (s.config.include_private ? (' · ' + privTotal + ' private') : '');

  document.getElementById('dlStat').textContent = fmtBytes(s.storage.downloads_bytes);
  const cap = s.storage.downloads_cap_bytes;
  const pct = cap > 0 ? Math.min(100, Math.round((s.storage.downloads_bytes / cap) * 100)) : 0;
  document.getElementById('dlBar').style.width = pct + '%';
  document.getElementById('dlSub').textContent =
    (cap > 0 ? ('Cap ' + fmtBytes(cap) + ' (' + pct + '%)') : 'Unlimited') +
    ' · Cache pool ' + fmtBytes(s.storage.cache_pool_bytes);

  document.getElementById('lanStat').textContent = s.lan_cache.sharing ? 'Active' : (s.config.lan_cache_share ? 'Needs key' : 'Off');
  document.getElementById('lanSub').textContent = s.lan_cache.sharing
    ? (s.lan_cache.listen_addr + ' · ' + s.lan_cache.hits_served + ' served (' + fmtBytes(s.lan_cache.bytes_served) + ')')
    : 'Set Sync passphrase or LAN key to share on Wi-Fi';

  document.getElementById('syncStat').textContent = s.embedded_sync.enabled ? (s.embedded_sync.vaults + ' vault(s)') : 'Disabled';
  document.getElementById('syncSub').textContent =
    s.embedded_sync.snapshots + ' snap · ' + s.embedded_sync.deltas + ' deltas · Last sync: ' +
    fmtTime(s.runtime.last_sync_ms) + (s.runtime.last_sync_error ? (' (' + s.runtime.last_sync_error + ')') : '');

  const port = (s.http_bind.split(':').pop() || '48222');
  const lanIp = (s.lan_ips && s.lan_ips[0]) ? s.lan_ips[0] : location.hostname;
  document.getElementById('syncUrlCopy').value = 'http://' + lanIp + ':' + port;

  const tokQ = adminToken() ? ('admin=' + encodeURIComponent(adminToken())) : '';
  document.getElementById('dlBackupBtn').href = '/api/backup/download' + (tokQ ? ('?' + tokQ) : '');
  const privBtn = document.getElementById('dlPrivBtn');
  privBtn.style.display = s.config.include_private ? 'inline-flex' : 'none';
  privBtn.href = '/api/backup/download?private=1' + (tokQ ? ('&' + tokQ) : '');

  document.getElementById('secPass').textContent = s.secrets.sync_passphrase_set ? 'Set' : 'Not set';
  document.getElementById('secEmbKey').textContent = s.secrets.embedded_sync_access_key_set ? 'Set' : 'Open';
  document.getElementById('secLanKey').textContent = s.secrets.lan_cache_key_set ? 'Active' : 'Not set';
  document.getElementById('secAdmin').textContent = s.secrets.admin_key_set ? 'Set' : 'LAN-only';

  const bl = document.getElementById('backupList');
  if (!s.backups || !s.backups.length) {
    bl.innerHTML = '<li class="sub">No saved snapshots yet.</li>';
  } else {
    bl.innerHTML = s.backups.map(b => {
      const href = '/api/backup/download?file=' + encodeURIComponent(b.name) + (tokQ ? ('&' + tokQ) : '');
      return '<li><span class="mono">' + b.name + ' <small class="sub">(' + fmtBytes(b.size_bytes) + ')</small></span><a class="btn" href="' + href + '">Download</a></li>';
    }).join('');
  }

  const lg = document.getElementById('logs');
  lg.innerHTML = (s.logs || []).map(l =>
    '<div class="line ' + (l.level === 'warn' ? 'warn' : '') + '"><span class="ts">' +
    fmtTime(l.ts_ms) + '</span>' + l.message.replace(/</g,'&lt;') + '</div>'
  ).join('') || '<div class="sub">No activity yet.</div>';

  if (!hydrated) { hydrateForm(s); hydrated = true; }
}

async function refresh() {
  try {
    const s = await api('/api/status');
    render(s);
    const delay = (s.runtime.updating || s.runtime.syncing) ? 3000 : 12000;
    clearTimeout(window._poll);
    window._poll = setTimeout(refresh, delay);
  } catch (e) {
    if (e.message !== 'Admin key required') toast(e.message);
  }
}

async function runAction(kind) {
  try {
    const r = await api('/api/action/' + kind, { method: 'POST' });
    toast(r.message || 'Done');
    setTimeout(refresh, 400);
  } catch (e) { toast('Error: ' + e.message); }
}

async function saveSettings() {
  if (!lastStatus) return;
  const c = Object.assign({}, lastStatus.config, {
    embedded_sync_enabled: document.getElementById('cfgEmbeddedSync').checked,
    embedded_sync_allow_new_vaults: document.getElementById('cfgAllowVaults').checked,
    lan_cache_share: document.getElementById('cfgLanShare').checked,
    cache_backend: document.getElementById('cfgCacheBackend').value,
    e2ee_cache_dir: document.getElementById('cfgE2eeDir').value.trim(),
    e2ee_cache_cap_mb: Math.max(1, parseInt(document.getElementById('cfgE2eeCapGb').value || '5', 10)) * 1024,
    hls_cache_cap_mb: Math.max(1, parseInt(document.getElementById('cfgHlsCapGb').value || '20', 10)) * 1024,
    hls_cache_enabled: document.getElementById('cfgHlsCache').checked,
    s3_endpoint: document.getElementById('cfgS3Ep').value.trim(),
    s3_bucket: document.getElementById('cfgS3Bucket').value.trim(),
    s3_region: document.getElementById('cfgS3Region').value.trim() || 'auto',
    cloud_cache_enabled: document.getElementById('cfgCloudCache').checked,
    public_sync_url: document.getElementById('cfgPublicSync').value.trim(),
    extra_sync_bind: document.getElementById('cfgExtraSyncBind').value.trim(),
    device_name: document.getElementById('cfgName').value.trim(),
    external_sync_url: document.getElementById('cfgExtSync').value.trim(),
    auto_download_manga: document.getElementById('cfgDlManga').checked,
    auto_download_anime: document.getElementById('cfgDlAnime').checked,
    auto_download_novel: document.getElementById('cfgDlNovel').checked,
    delete_read_downloads: document.getElementById('cfgDelRead').checked,
    include_private: document.getElementById('cfgPrivate').checked,
    download_cap_mb: parseInt(document.getElementById('cfgDlCap').value || '0', 10),
    max_downloads_per_update: parseInt(document.getElementById('cfgMaxDl').value || '20', 10),
    update_interval_mins: parseInt(document.getElementById('cfgUpdMin').value || '60', 10),
    sync_interval_mins: parseInt(document.getElementById('cfgSyncMin').value || '5', 10),
    auto_backup_hours: parseInt(document.getElementById('cfgBakHrs').value || '24', 10),
    auto_backup_keep: parseInt(document.getElementById('cfgBakKeep').value || '7', 10),
    cache_pool_mb: parseInt(document.getElementById('cfgCacheMb').value || '1024', 10),
    anime_quality: document.getElementById('cfgAnimeQ').value,
  });
  const patch = { config: c };
  const p = document.getElementById('cfgPass').value; if (p) patch.sync_passphrase = p;
  const ek = document.getElementById('cfgEmbKey').value; if (ek) patch.embedded_sync_access_key = ek;
  const lk = document.getElementById('cfgLanKey').value; if (lk) patch.lan_cache_key = lk;
  const ak = document.getElementById('cfgAdmin').value; if (ak) patch.admin_key = ak;
  const s3ak = document.getElementById('cfgS3Ak').value; if (s3ak) patch.s3_access_key = s3ak;
  const s3sk = document.getElementById('cfgS3Sk').value; if (s3sk) patch.s3_secret_key = s3sk;
  try {
    await api('/api/config', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify(patch) });
    ['cfgPass','cfgEmbKey','cfgLanKey','cfgAdmin','cfgS3Ak','cfgS3Sk'].forEach(id => document.getElementById(id).value = '');
    if (ak) sessionStorage.setItem('holo_admin', ak.trim());
    hydrated = false;
    toast('Settings saved');
    refresh();
  } catch (e) { toast('Save failed: ' + e.message); }
}

async function uploadRestore() {
  const input = document.getElementById('restoreFile');
  if (!input.files || !input.files.length) { toast('Choose a .tachibk file first'); return; }
  const file = input.files[0];
  try {
    toast('Restoring ' + file.name + '…');
    const buf = await file.arrayBuffer();
    const r = await api('/api/backup/restore', {
      method: 'POST',
      headers: { 'Content-Type': 'application/octet-stream' },
      body: buf,
    });
    toast('Restored ' + r.manga_added + ' titles, ' + r.chapters_added + ' chapters');
    input.value = '';
    refresh();
  } catch (e) { toast('Restore failed: ' + e.message); }
}

async function importCookies() {
  try {
    const body = {
      url: document.getElementById('ckUrl').value.trim(),
      cookie: document.getElementById('ckHeader').value.trim(),
      user_agent: document.getElementById('ckUa').value.trim(),
    };
    const r = await api('/api/cookies', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify(body) });
    toast('Imported ' + r.imported + ' cookie(s)');
  } catch (e) { toast('Cookie import failed: ' + e.message); }
}

refresh();
</script>
</body>
</html>
"##;
