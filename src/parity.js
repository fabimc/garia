// Decisions behind the uTorrent-parity controls. Kept here so the list, the
// detail panel, and the tests agree on what "stalled", "healthy", and "high
// priority" mean. aria2 has no per-file piece priority and no tracker status,
// so the rules below are the closest honest reading of those ideas.

const TIER = ["high", "normal", "low"];

export function notificationPermissionMessage(isGranted) {
  return isGranted
    ? null
    : "Desktop notifications are blocked. Allow notifications for Garia in system settings.";
}

function asString(value) {
  return String(value ?? "").trim();
}

function isFalseSelection(value) {
  const text = asString(value).toLowerCase();
  return value === false || text === "false" || value === 0;
}

function isTrueSelection(value) {
  const text = asString(value).toLowerCase();
  return value === true || text === "true";
}

function normalizePriority(value) {
  if (value === false || value === null || value === undefined || value === 0) return "normal";
  const text = asString(value).toLowerCase();
  return text || "normal";
}

export function isTorrentDownload(dl) {
  if (!dl) return false;
  return Boolean(dl.bittorrent || dl.infoHash);
}

// aria2 can still report the last speed for a moment after a pause. Only a
// running download has a download speed worth showing.
export function rowDownloadSpeed(dl) {
  return dl?.status === "active" ? Number(dl.downloadSpeed) || 0 : 0;
}

export function fileDone(file) {
  const length = Number(file?.length) || 0;
  const got = Number(file?.completedLength) || 0;
  return length > 0 && got >= length;
}

// High files come first, then Normal, then Low. Off is left out. A file whose
// size is still unknown counts as unfinished, so a magnet does not skip ahead
// of the files the user asked for first.
export function desiredIndices(files) {
  const rows = (files || [])
    .map((file) => ({
      index: Number(file.index),
      priority: normalizePriority(file.priority),
      done: fileDone(file),
    }))
    .filter((file) => file.priority !== "off" && Number.isFinite(file.index));
  if (!rows.length) return [];

  const pending = rows.filter((file) => !file.done);
  const active = pending.length
    ? TIER.find((tier) => pending.some((file) => file.priority === tier)) || "low"
    : "low";
  const allow = new Set(TIER.slice(0, TIER.indexOf(active) + 1));
  return rows
    .filter((file) => allow.has(file.priority))
    .map((file) => file.index)
    .sort((a, b) => a - b);
}

export function prioritiesNeedAdvance(files) {
  return (files || []).some((file) => {
    const priority = normalizePriority(file?.priority);
    return priority && priority !== "normal";
  });
}

export function indicesDiffer(current, wanted) {
  const a = current || [];
  const b = wanted || [];
  return a.length !== b.length || a.some((n, i) => n !== b[i]);
}

export function selectedIndicesOf(files) {
  return (files || [])
    .filter((file) => !isFalseSelection(file?.selected))
    .map((file) => Number(file.index))
    .filter((n) => Number.isFinite(n))
    .sort((a, b) => a - b);
}

// Connected seeds and peers, which is all aria2 reports. The whole swarm is
// not in the RPC, so "healthy" means the peers we can actually reach.
export function torrentHealth({ seeders = 0, leechers = 0, peers = 0 } = {}) {
  const seeds = Math.max(0, Number(seeders) || 0);
  const leech = Math.max(0, Number(leechers) || 0);
  const connected = Math.max(0, Number(peers) || 0);
  let label = "No peers";
  if (seeds >= 5 || (seeds >= 2 && connected >= 4)) label = "Healthy";
  else if (seeds >= 1) label = "OK";
  else if (connected > 0 || leech > 0) label = "Weak";
  return {
    label,
    seeds,
    leechers: leech,
    peers: connected,
    title: `${seeds} seeds · ${leech} leechers · ${connected} connected`,
  };
}

// A torrent with metadata, no speed, and nobody to talk to. Fetching the
// metainfo (no size yet) is not stalled — there is nothing to stall on.
export function isStalled(dl) {
  if (!isTorrentDownload(dl)) return false;
  if (dl.status !== "active" || dl.seeder === "true") return false;
  const total = Number(dl.totalLength) || 0;
  const done = Number(dl.completedLength) || 0;
  if (!(total > 0) || done >= total) return false;
  const speed = Number(dl.downloadSpeed) || 0;
  const peers = Number(dl.connections) || 0;
  return speed === 0 && peers === 0;
}

export function seedUntilLabel(ratio, minutes) {
  const share = Number(ratio) || 0;
  const mins = Number(minutes) || 0;
  if (share <= 0 && mins <= 0) return "Seed until you stop it";
  const parts = [];
  if (share > 0) parts.push(`ratio ${share}×`);
  if (mins > 0) parts.push(`${mins} min`);
  return `Seed until ${parts.join(" or ")}`;
}

export function placeInQueue(order, moving, where) {
  const set = new Set(moving || []);
  const picked = (order || []).filter((gid) => set.has(gid));
  if (!picked.length) return (order || []).slice();
  const rest = (order || []).filter((gid) => !set.has(gid));
  if (!rest.length) return (order || []).slice();
  return where === "end" ? [...rest, ...picked] : [...picked, ...rest];
}

export function sameOrder(a, b) {
  return (a || []).length === (b || []).length && (a || []).every((gid, i) => gid === b[i]);
}

export function trackerRows(announceList) {
  const rows = [];
  const tiers = Array.isArray(announceList) ? announceList : [];
  tiers.forEach((tier, index) => {
    const urls = Array.isArray(tier) ? tier : [tier];
    for (const url of urls) {
      if (!url) continue;
      rows.push({ tier: index + 1, url: String(url) });
    }
  });
  return rows;
}

// aria2 does not say which tracker answered. A connected peer is the only
// evidence that the list is doing its job.
export function trackerStatus(peerCount) {
  return Number(peerCount) > 0 ? "Working" : "Waiting";
}

// A custom cap, typed as kilobytes per second. Blank is "no custom cap".
// Negative and non-numeric values are refused rather than treated as zero.
export function parseKilobytes(text) {
  const raw = String(text ?? "").trim();
  if (!raw) return 0;
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.round(n * 1024);
}

export function leechersOf({ connections = 0, seeders = 0, peers = [] } = {}) {
  const list = Array.isArray(peers) ? peers : [];
  if (list.length) return list.filter((peer) => peer?.seeder !== "true").length;
  return Math.max(0, (Number(connections) || 0) - (Number(seeders) || 0));
}

// Why a paused row is waiting — queue stopped, schedule window, or a start time.
export function scheduleHoldNote({
  held = false,
  startAtLabel = "",
  queueStopped = false,
  scheduleBlocked = false,
  scheduleStartLabel = "",
} = {}) {
  if (!held) return "";
  if (startAtLabel) return `starts ${startAtLabel}`;
  if (queueStopped) return "Queue stopped";
  if (scheduleBlocked && scheduleStartLabel) return `starts ${scheduleStartLabel}`;
  return "held";
}

// Longer copy for tooltips and the schedule chip: Folx users need to know a
// hold still means something after Quit and Open again.
export function schedulePersistHint({
  hasStartAt = false,
  queueStopped = false,
  scheduleBlocked = false,
} = {}) {
  if (hasStartAt) return "This start time survives a relaunch.";
  if (queueStopped) return "The queue stays stopped after a relaunch until you start it.";
  if (scheduleBlocked) return "The daily window keeps holding downloads after a relaunch while it is shut.";
  return "Schedule holds survive a relaunch.";
}

const FAILURE_LABELS = {
  checksum: "Checksum",
  network: "Network",
  disk: "Disk",
  auth: "Login",
  server: "Server",
  media: "Media merge",
  unknown: "Error",
};

export function failureCategoryLabel(kind) {
  return FAILURE_LABELS[kind] || "";
}

// aria2's "file exists, but a control file (*.aria2) does not exist" message
// names a long path. The row only has room for the fact; the tooltip keeps
// the sentence.
export function diskConflictLabel(message) {
  const text = String(message || "");
  if (/control file/i.test(text) && /exist/i.test(text)) return "File already exists";
  return "";
}

export function failureKind({ errorCode, errorMessage, jobError } = {}) {
  if (jobError) return "media";
  const code = Number(errorCode) || 0;
  const msg = String(errorMessage || "").toLowerCase();
  if (code === 32) return "checksum";
  if (code === 24) return "auth";
  if ([9, 15, 16, 17, 18, 14, 13].includes(code)) return "disk";
  if ([2, 6, 19].includes(code)) return "network";
  if ([3, 4, 8, 22, 23, 29].includes(code)) return "server";
  if (/status=(403|401|404|429|500|502|503)/.test(msg)) return "server";
  if (/timed out|timeout|network|resolve|connection reset|refused/.test(msg)) return "network";
  if (/checksum|hash|digest/.test(msg)) return "checksum";
  if (/space|disk|no such file|permission|read-only/.test(msg)) return "disk";
  if (code) return "unknown";
  return "";
}

// The seven digests and their lengths are aria2's, not a convention borrowed
// from elsewhere.
const CHECKSUM_ALGOS = {
  8: "adler32", 32: "md5", 40: "sha-1", 56: "sha-224",
  64: "sha-256", 96: "sha-384", 128: "sha-512",
};

const ALGO_LABELS = {
  adler32: "Adler-32", md5: "MD5", "sha-1": "SHA-1", "sha-224": "SHA-224",
  "sha-256": "SHA-256", "sha-384": "SHA-384", "sha-512": "SHA-512",
};

function algoDigits(algo) {
  return Number(Object.keys(CHECKSUM_ALGOS).find((n) => CHECKSUM_ALGOS[n] === algo)) || 0;
}

function normalizeAlgo(text) {
  const t = text.toLowerCase().replace(/-/g, "");
  return t === "adler32" || t === "md5" ? t : `sha-${t.slice(3)}`;
}

export function parseChecksum(text) {
  const raw = String(text || "").trim();
  if (!raw) return null;

  const named = raw.match(/\b(adler-?32|md5|sha-?(?:224|256|384|512|1))\b[\s:=]*/i);
  const claimed = named ? normalizeAlgo(named[1]) : "";
  const rest = named ? raw.slice(named.index + named[0].length) : raw;

  const hex = (t) => /^[0-9a-f]+$/i.test(t);
  const tokens = rest.split(/[\s,]+/).filter(Boolean);
  let digest = tokens.find((t) => hex(t) && CHECKSUM_ALGOS[t.length]);
  if (!digest && tokens.length > 1 && tokens.every(hex)) {
    const joined = tokens.join("");
    if (CHECKSUM_ALGOS[joined.length]) digest = joined;
  }
  if (!digest) {
    const attempt = tokens.find(hex);
    if (claimed && attempt) {
      return { error: `A ${ALGO_LABELS[claimed]} hash is ${algoDigits(claimed)} hex digits long, and that one is ${attempt.length}.` };
    }
    return { error: "That isn't a hash garia can read. It takes 32, 40, 56, 64, 96 or 128 hex digits — on their own, or after something like sha256=." };
  }

  digest = digest.toLowerCase();
  const implied = CHECKSUM_ALGOS[digest.length];
  if (claimed && claimed !== implied) {
    return { error: `A ${ALGO_LABELS[claimed]} hash is ${algoDigits(claimed)} hex digits long, and that one is ${digest.length}.` };
  }
  const algo = claimed || implied;
  return { algo, digest, spec: `${algo}=${digest}`, label: ALGO_LABELS[algo] };
}

export function splitChecksum(spec) {
  const text = String(spec || "");
  const at = text.indexOf("=");
  if (at < 1) return null;
  const algo = text.slice(0, at).toLowerCase();
  return { algo, digest: text.slice(at + 1), label: ALGO_LABELS[algo] || algo.toUpperCase(), spec: text };
}

// Playlist rule ids match QUALITY_RULES in the add dialog.
export function pickByRule(choices, rule) {
  if (!choices?.length) return null;
  const audio = choices.find((c) => c.label === "Audio");
  if (rule === "audio") return audio || choices[choices.length - 1];

  const pictures = choices.filter((c) => c !== audio);
  if (!pictures.length) return choices[0];
  if (rule === "best") return pictures[0];

  const cap = Number(rule);
  return (
    pictures.find((c) => (parseInt(c.label, 10) || 0) <= cap) ||
    pictures[pictures.length - 1]
  );
}

// XDM-style copy for empty states, media capture, limits, and failure recovery
// (P3–P5 in docs/XDM-Parity-Plan.md). Shared so list, detail, and settings agree.

export function connectionStateAfterPollError(firstPoll, startupGraceUntil, now) {
  return firstPoll && now < startupGraceUntil ? "waiting" : "error";
}

export function formatEmptyQueueState({
  filter = "all",
  hasAnyDownloads = false,
  connError = false,
  modNHint = "Ctrl+N",
  hasSearch = false,
  queueStopped = false,
} = {}) {
  if (connError) {
    return {
      title: "Can't reach aria2",
      sub: "Start aria2 and garia will reconnect on its own",
      action: null,
    };
  }
  if (hasAnyDownloads) {
    if (String(filter).startsWith("cat:")) {
      return {
        title: "Nothing in this category",
        sub: "Downloads that land in this folder show up here",
        action: null,
      };
    }
    if (String(filter).startsWith("pkg:")) {
      return {
        title: "Nothing left in this package",
        sub: "Finished or removed downloads drop out of the package list",
        action: null,
      };
    }
    if (filter === "torrents") {
      return {
        title: "No torrents",
        sub: "Magnets and .torrent files show up here — File → Open Torrent, or drop one on the window",
        action: { id: "new-download", label: "Add torrent or link" },
      };
    }
    if (filter === "waiting") {
      if (queueStopped) {
        return {
          title: "No queued downloads",
          sub: "The queue is stopped — Start Queue lets waiting downloads run",
          action: { id: "start-queue", label: "Start Queue" },
        };
      }
      return {
        title: "No queued downloads",
        sub: "Queued rows appear here before they start",
        action: { id: "new-download", label: `New download (${modNHint})` },
      };
    }
    if (filter === "error") {
      return {
        title: "No failed downloads",
        sub: `Drop a link or press ${modNHint} to add a download`,
        action: { id: "new-download", label: `New download (${modNHint})` },
      };
    }
    if (filter === "complete") {
      return {
        title: "Nothing completed yet",
        sub: "Finished downloads land here — Clear Completed clears the list without deleting files",
        action: { id: "open-folder", label: "Open download folder" },
      };
    }
    if (hasSearch) {
      return {
        title: "Nothing matches this view",
        sub: "Try a different filter or clear the search field",
        action: { id: "clear-search", label: "Clear search" },
      };
    }
    return {
      title: "Nothing matches this view",
      sub: "Switch to All, or add a download",
      action: filter === "all"
        ? { id: "new-download", label: `New download (${modNHint})` }
        : { id: "view-all", label: "Show all downloads" },
    };
  }
  return {
    title: "No downloads yet",
    sub: `Drag a URL or .torrent file anywhere, copy a file link, or hit ${modNHint}, or install the browser extension to catch links and video pages`,
    action: { id: "new-download", label: `New download (${modNHint})` },
  };
}

export function formatRecoverableNextStep(errorCode) {
  const code = Number(errorCode);
  if (code === 24) return "Add a login in Settings, then Retry.";
  if (code === 32) return "Check the checksum or remove the row and download again.";
  if (code === 29) return "Wait and use Retry when the server is less busy.";
  if (code === 19) return "Check your network or DNS, then Retry.";
  if (code === 17) return "Free disk space or pick another folder, then Retry.";
  return "Retry re-queues the download with the same options.";
}

export function formatIntegrityFailureReason(errorCode) {
  const code = Number(errorCode);
  if (code === 32) return "Checksum mismatch — the file on disk does not match what was promised.";
  if (code === 26) return "The torrent metainfo is corrupt.";
  return "";
}

export function formatFfmpegMergeLine({ hasFfmpeg = false, ffmpegSource = "" } = {}) {
  if (!hasFfmpeg) {
    return "No ffmpeg — the bundled one is missing, so only single-file qualities are offered.";
  }
  if (ffmpegSource === "system") {
    return "Merging uses your own ffmpeg.";
  }
  return "Merging uses the ffmpeg garia ships, so split video-and-audio qualities are available.";
}

/** The license lines describe the copies Garia ships. A package can leave a
    tool to the system, and then its line is not ours to give. */
export function renderShippedLicenses(tools, root = document) {
  for (const tool of tools) {
    if (tool.shipped) continue;
    const line = root.querySelector(`[data-license="${tool.id}"]`);
    if (line) line.textContent = "Not part of this package. Garia uses the copy on your system, under that copy’s license.";
  }
}

export function formatCaptureFlowHint(source) {
  if (source === "clipboard") {
    return "Link copied — confirm in Add Download or start from the banner.";
  }
  if (source === "extension") {
    return "Sent from the browser — review the URL and folder before adding.";
  }
  return "Paste a URL, drop a file, or capture from the browser extension.";
}

export function formatMediaQualityLabel({ height = 0, ext = "", formatId = "", kind = "" } = {}) {
  const h = Number(height);
  const res = h > 0 ? `${h}p` : "";
  const container = String(ext || formatId || "").trim();
  const kindLabel = kind === "merge" ? "merge"
    : kind === "audio" ? "audio"
      : kind === "fallback" ? "fallback"
        : kind === "complete" ? "one file"
          : "";
  const bits = [res, container, kindLabel].filter(Boolean);
  return bits.length ? bits.join(" · ") : "stream";
}

export function formatSpeedLimitScope({ perDownloadBytes = 0, modeBytes = 0, mode = "full" } = {}) {
  const cap = Number(perDownloadBytes) || 0;
  const modeCap = Number(modeBytes) || 0;
  if (cap > 0) {
    return `This download has its own cap (${cap} B/s), overriding the traffic mode.`;
  }
  if (mode && mode !== "full" && modeCap > 0) {
    return `Traffic mode “${mode}” limits all active downloads (${modeCap} B/s).`;
  }
  return "No per-download cap — the app-wide traffic mode applies.";
}

export function formatTorrentStateMessage(dl) {
  if (!dl) return "";
  if (dl.status === "seeding") return "Seeding — sharing completed pieces with the swarm.";
  if (dl.status === "active" && isStalled(dl)) {
    return "Stalled — no peers connected, so nothing is arriving.";
  }
  if (dl.status === "active" && dl.seeder === "true") return "Uploading to the swarm.";
  if (dl.status === "waiting") return "Queued — will start when a slot opens.";
  if (dl.status === "paused") return "Paused — resume when you are ready.";
  if (dl.status === "error") return "Failed — read the message below and Retry if offered.";
  return "";
}

export function formatChecksumStatus({ hasChecksum = false, verified = false } = {}) {
  if (!hasChecksum) return "No checksum was set for this download.";
  if (verified) return "Checksum matched — the file is verified.";
  return "Checksum pending or failed — see the row status.";
}

export function formatDetailBadge(dl) {
  if (!dl) return "";
  if (isTorrentDownload(dl)) return "Torrent";
  if (dl.job) return "Video";
  return "HTTP";
}

export function formatFilePriorityLabel(priority) {
  const tier = normalizePriority(priority);
  const labels = { high: "High", normal: "Normal", low: "Low", off: "Off" };
  return labels[tier] || "Normal";
}

// The four choices a torrent file can be given. Off is a choice, not the
// absence of one: it is how a file stays out of the download.
export const FILE_PRIORITY_TIERS = ["high", "normal", "low", "off"];

export const priorityDisplay = formatFilePriorityLabel;

// Active, peers connected, but barely moving — not stalled (zero peers).
export function isSlowDownload(dl, minSpeedBytes = 1024) {
  if (!isTorrentDownload(dl)) return false;
  if (dl.status !== "active" || dl.seeder === "true") return false;
  const total = Number(dl.totalLength) || 0;
  const done = Number(dl.completedLength) || 0;
  if (!(total > 0) || done >= total) return false;
  if (isStalled(dl)) return false;
  const speed = Number(dl.downloadSpeed) || 0;
  const peers = Number(dl.connections) || 0;
  return peers > 0 && speed > 0 && speed < minSpeedBytes;
}

// What to show on a torrent row when the user set non-default file tiers.
export function prioritySummary(files) {
  const rows = (files || [])
    .map((file) => ({
      priority: normalizePriority(file.priority),
      done: fileDone(file),
    }))
    .filter((file) => file.priority !== "off" && !file.done);
  if (!rows.length) return null;
  const pending = rows.map((r) => r.priority);
  if (pending.some((p) => p === "high")) {
    return { label: "High first", title: "High-priority files download before Normal and Low." };
  }
  if (pending.some((p) => p === "low") && !pending.some((p) => p === "normal")) {
    return { label: "Low only", title: "Only Low-priority files are still waiting." };
  }
  // Default Normal-only queues are not a custom priority layout.
  if (pending.every((p) => p === "normal") || pending.every((p) => p === "off")) return null;
  return { label: "Custom files", title: "This torrent uses custom per-file priorities." };
}

export function bulkPriorityMap(files, action, checkedIndices) {
  const checked = new Set(checkedIndices || []);
  const out = {};
  for (const file of files || []) {
    const index = Number(file.index);
    if (!Number.isFinite(index)) continue;
    const key = String(index);
    const current = normalizePriority(file.priority);
    if (action === "all-high") out[key] = "high";
    else if (action === "all-normal") out[key] = "normal";
    else if (action === "all-low") out[key] = "low";
    else if (action === "all-off") out[key] = "off";
    else if (action === "checked-high" && checked.has(index)) out[key] = "high";
    else if (action === "checked-normal" && checked.has(index)) out[key] = "normal";
    else if (action === "checked-low" && checked.has(index)) out[key] = "low";
    else if (action === "checked-off" && checked.has(index)) out[key] = "off";
    else out[key] = current;
  }
  return out;
}

// One line of guidance for recoverable failures (tooltip / detail panel).
export function recoveryNextStep(dl) {
  if (!dl || dl.status !== "error") return "";
  const code = Number(dl.errorCode);
  if (code === 24) return "Add a login in Settings, then retry.";
  if (code === 9) return "Free disk space, then retry.";
  if (code === 32) return "Check the checksum or download again without one.";
  if (code === 6 || code === 2) return "Check your connection, then retry.";
  if (code === 3 || code === 4 || code === 8) return "The file may be gone or the link changed — try a fresh URL.";
  if (code === 13) return "Remove or rename the existing file, then retry.";
  if (code === 29) return "Wait a few minutes and retry.";
  if (code === 5) return "Raise the speed limit or traffic mode, then retry.";
  return "Use Retry on the row or Download → Retry Failed.";
}

// Bulk intake. A pasted page, or "download all links", mixes files with
// ordinary pages. Files start selected. Pages do not, because adding a page
// as a URL saves its HTML. Content kinds (video, archive, …) are the JD-style
// labels on top of File/Page so a dump can be filtered before it starts.

const CONTENT_EXTS = {
  video: new Set(["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp", "ts"]),
  audio: new Set(["mp3", "flac", "wav", "aac", "ogg", "oga", "m4a", "wma", "opus", "aiff", "alac"]),
  document: new Set([
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp",
    "rtf", "txt", "csv", "epub", "mobi", "djvu",
  ]),
  disk: new Set(["iso", "dmg", "img", "xip"]),
  archive: new Set([
    "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "pkg",
    "exe", "msi", "deb", "rpm", "apk", "jar", "bin",
  ]),
};

const MIME_BY_EXT = {
  mp4: "video/mp4", mkv: "video/x-matroska", webm: "video/webm", avi: "video/x-msvideo",
  mov: "video/quicktime", mp3: "audio/mpeg", flac: "audio/flac", wav: "audio/wav",
  m4a: "audio/mp4", ogg: "audio/ogg", pdf: "application/pdf", zip: "application/zip",
  rar: "application/vnd.rar", "7z": "application/x-7z-compressed", tar: "application/x-tar",
  gz: "application/gzip", iso: "application/x-iso9660-image", dmg: "application/x-apple-diskimage",
  img: "application/octet-stream", xip: "application/x-xip",
  exe: "application/vnd.microsoft.portable-executable", torrent: "application/x-bittorrent",
  jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", gif: "image/gif", webp: "image/webp",
  txt: "text/plain", csv: "text/csv", json: "application/json", xml: "application/xml",
};

const CONTENT_LABELS = {
  video: "Video",
  audio: "Audio",
  archive: "Archive",
  disk: "Disk image",
  document: "Document",
  magnet: "Magnet",
  torrent: "Torrent",
  page: "Page",
  other: "File",
};

export function extensionOfUrl(url) {
  const path = String(url || "").split(/[?#]/, 1)[0];
  const name = path.split("/").pop() || "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

export function mimeHintFromExt(ext) {
  const key = String(ext || "").toLowerCase();
  if (!key) return "";
  return MIME_BY_EXT[key] || (CONTENT_EXTS.video.has(key) ? `video/${key}`
    : CONTENT_EXTS.audio.has(key) ? `audio/${key}`
      : CONTENT_EXTS.archive.has(key) || CONTENT_EXTS.disk.has(key) ? `application/${key}`
        : CONTENT_EXTS.document.has(key) ? `application/${key}`
          : "");
}

export function contentKindFromUrl(url) {
  const raw = String(url ?? "").trim();
  if (/^magnet:/i.test(raw)) return "magnet";
  const ext = extensionOfUrl(raw);
  if (ext === "torrent") return "torrent";
  if (CONTENT_EXTS.video.has(ext)) return "video";
  if (CONTENT_EXTS.audio.has(ext)) return "audio";
  if (CONTENT_EXTS.disk.has(ext)) return "disk";
  if (CONTENT_EXTS.archive.has(ext)) return "archive";
  if (CONTENT_EXTS.document.has(ext)) return "document";
  return "other";
}

export function contentKindLabel(content) {
  return CONTENT_LABELS[content] || CONTENT_LABELS.other;
}

// `direct` / `isDirectFile` may be a boolean or a URL → bool predicate.
function resolveDirectFilePredicate(isDirectFile) {
  if (typeof isDirectFile === "function") return isDirectFile;
  if (typeof isDirectFile === "boolean") return () => isDirectFile;
  return () => false;
}

export function classifyIntakeUrl(url, isDirectFile = false) {
  const raw = String(url ?? "").trim();
  const directFile = resolveDirectFilePredicate(isDirectFile);
  if (/^magnet:/i.test(raw)) {
    return {
      kind: "magnet",
      label: "Magnet",
      file: true,
      content: "magnet",
      contentLabel: "Magnet",
      mime: "",
      ext: "",
    };
  }
  if (/^ftps?:\/\//i.test(raw)) {
    const file = Boolean(directFile(raw));
    const content = file ? contentKindFromUrl(raw) : "other";
    const ext = file ? extensionOfUrl(raw) : "";
    return {
      kind: file ? "ftp-file" : "ftp",
      label: file ? (contentKindLabel(content) === "File" ? "FTP file" : contentKindLabel(content)) : "FTP folder",
      file,
      content: file ? content : "other",
      contentLabel: file ? contentKindLabel(content) : "Folder",
      mime: file ? mimeHintFromExt(ext) : "",
      ext,
    };
  }
  if (/^https?:\/\//i.test(raw)) {
    const file = Boolean(directFile(raw));
    if (!file) {
      return {
        kind: "page",
        label: "Page",
        file: false,
        content: "page",
        contentLabel: "Page",
        mime: "text/html",
        ext: "",
      };
    }
    const content = contentKindFromUrl(raw);
    const ext = extensionOfUrl(raw);
    const contentLabel = contentKindLabel(content);
    return {
      kind: "file",
      label: contentLabel === "File" ? "File" : contentLabel,
      file: true,
      content,
      contentLabel,
      mime: mimeHintFromExt(ext),
      ext,
    };
  }
  return {
    kind: "other",
    label: "Link",
    file: false,
    content: "other",
    contentLabel: "Link",
    mime: "",
    ext: "",
  };
}

export function reviewIntake(urls, { isDirectFile, alreadyHave } = {}) {
  const seen = new Set();
  const rows = [];
  const directFile = resolveDirectFilePredicate(isDirectFile);
  for (const url of urls || []) {
    const raw = String(url ?? "").trim();
    if (!raw || seen.has(raw)) continue;
    seen.add(raw);
    const kind = classifyIntakeUrl(raw, directFile);
    const queued = Boolean(alreadyHave?.(raw));
    rows.push({
      url: raw,
      ...kind,
      queued,
      selected: !queued && kind.file,
    });
  }
  return rows;
}

// "All" and "Files" skip anything already in the list. A manual tick can
// still put one back; the shortcuts should not. Video / Archive / Disk /
// Audio only tick that content kind — pages stay off.
export function applyIntakePick(rows, mode) {
  return (rows || []).map((row) => {
    if (row.queued) return { ...row, selected: false };
    if (mode === "none") return { ...row, selected: false };
    if (mode === "all") return { ...row, selected: true };
    if (mode === "files") return { ...row, selected: Boolean(row.file) };
    if (mode === "video" || mode === "archive" || mode === "disk" || mode === "audio" || mode === "document") {
      return { ...row, selected: row.content === mode };
    }
    return { ...row };
  });
}

export function filterIntake(rows, {
  content = "",
  host = "",
  selectedOnly = false,
  fileOnly = false,
} = {}) {
  const wantHost = String(host || "").trim().toLowerCase();
  const wantContent = String(content || "").trim().toLowerCase();
  return (rows || []).filter((row) => {
    if (selectedOnly && !row.selected) return false;
    if (fileOnly && !row.file) return false;
    if (wantContent && row.content !== wantContent) return false;
    if (wantHost) {
      let rowHost = "";
      try { rowHost = new URL(row.url).hostname.toLowerCase(); } catch { /* ignore */ }
      if (!rowHost.includes(wantHost)) return false;
    }
    return true;
  });
}

export function formatIntakeMeta(row) {
  if (!row) return { kindLabel: "", contentLabel: "", mime: "", host: "" };
  let host = "";
  try { host = new URL(row.url).hostname; } catch { /* ignore */ }
  return {
    kindLabel: row.label || "",
    contentLabel: row.contentLabel || contentKindLabel(row.content),
    mime: row.mime || mimeHintFromExt(row.ext) || "",
    host,
  };
}

export function intakeReviewHint(rows) {
  const list = rows || [];
  if (!list.length) return "";
  const files = list.filter((row) => row.file && !row.queued).length;
  const others = list.filter((row) => !row.file && !row.queued).length;
  const queued = list.filter((row) => row.queued).length;
  const videos = list.filter((row) => row.content === "video" && !row.queued).length;
  const archives = list.filter((row) => row.content === "archive" && !row.queued).length;
  const disks = list.filter((row) => row.content === "disk" && !row.queued).length;
  const parts = [];
  if (files && others) {
    const fileBit = files === 1 ? "1 file starts selected" : `${files} files start selected`;
    const otherBit = others === 1
      ? "1 other link stays off until you tick it"
      : `${others} other links stay off until you tick them`;
    parts.push(`${fileBit}. ${otherBit}.`);
  } else if (others) {
    parts.push("None of these name a file yet. Tick the ones you want before they start.");
  } else if (files) {
    parts.push("Every link already names a file. Untick any you do not want.");
  }
  if (videos || archives || disks) {
    const bits = [];
    if (archives) bits.push(archives === 1 ? "1 archive" : `${archives} archives`);
    if (videos) bits.push(videos === 1 ? "1 video" : `${videos} videos`);
    if (disks) bits.push(disks === 1 ? "1 disk image" : `${disks} disk images`);
    parts.push(`In this batch: ${bits.join(", ")}.`);
  }
  if (queued) parts.push(`${queued} already in the list.`);
  return parts.join(" ");
}

// A batch of related links becomes one package so pause/retry/clear can act
// on the set later. aria2 still owns each gid; the package is app-side only.

export function newPackageId(now = Date.now()) {
  const stamp = Number(now) || Date.now();
  return `pkg-${stamp.toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

export function packageDisplayName({ referrer = "", host = "", count = 0 } = {}) {
  let fromRef = "";
  try { fromRef = referrer ? new URL(referrer).hostname : ""; } catch { /* ignore */ }
  const site = String(fromRef || host || "").replace(/^www\./i, "").trim();
  const n = Math.max(0, Number(count) || 0);
  if (site && n > 1) return `${site} (${n})`;
  if (site) return site;
  if (n > 1) return `Batch of ${n}`;
  return "Package";
}

export function packageSummary(items) {
  const rows = items || [];
  const summary = {
    total: rows.length,
    active: 0,
    waiting: 0,
    paused: 0,
    error: 0,
    complete: 0,
    seeding: 0,
    merging: 0,
  };
  for (const dl of rows) {
    const status = dl?.status;
    if (status && summary[status] !== undefined) summary[status] += 1;
  }
  return summary;
}

export function groupDownloadsByPackage(downloads, packageOfGid) {
  const buckets = new Map();
  const ungrouped = [];
  for (const dl of downloads || []) {
    const pkg = packageOfGid?.(dl?.gid);
    if (!pkg?.id) {
      ungrouped.push(dl);
      continue;
    }
    let bucket = buckets.get(pkg.id);
    if (!bucket) {
      bucket = { id: pkg.id, name: pkg.name || "Package", items: [] };
      buckets.set(pkg.id, bucket);
    }
    bucket.items.push(dl);
  }
  return { packages: [...buckets.values()], ungrouped };
}

// Package-scoped menu verbs. Only offered when the selection shares one
// package, so a mixed selection does not invent a group.
export function packageActions({
  samePackage = false,
  failed = 0,
  active = 0,
  waiting = 0,
  paused = 0,
  completed = 0,
  packageSize = 0,
  selected = 0,
} = {}) {
  if (!samePackage) return [];
  const items = [];
  const size = Math.max(0, Number(packageSize) || 0);
  const picked = Math.max(0, Number(selected) || 0);
  if (size > picked) items.push({ action: "select-package", label: "Select Package" });
  if ((Number(active) || 0) + (Number(waiting) || 0) > 0) {
    items.push({ action: "pause-package", label: "Pause Package" });
  }
  if ((Number(paused) || 0) > 0) {
    items.push({ action: "resume-package", label: "Resume Package" });
  }
  if ((Number(failed) || 0) > 0) {
    items.push({ action: "retry-package", label: "Retry Failed in Package" });
  }
  if ((Number(completed) || 0) > 0) {
    items.push({ action: "clear-package-completed", label: "Clear Completed in Package" });
  }
  return items;
}

// Why a single link is waiting, failed, or blocked — for the row tooltip and
// the detail panel, so a schedule hold and a rate limit read differently.
export function formatWaitReason({
  status = "",
  held = false,
  holdNote = "",
  queueStopped = false,
  scheduleBlocked = false,
  scheduleStartLabel = "",
  errorCode = 0,
  errorMessage = "",
  jobError = "",
} = {}) {
  if (held) {
    if (holdNote) return holdNote;
    return scheduleHoldNote({
      held: true,
      queueStopped,
      scheduleBlocked,
      scheduleStartLabel,
    }) || "held";
  }
  if (status === "waiting") {
    if (queueStopped) return "Queue is stopped — Start Queue to let it run.";
    return "Waiting for a free slot in the queue.";
  }
  if (status === "error") {
    if (Number(errorCode) === 5 || /speed|rate.?limit|throttl/i.test(String(errorMessage || ""))) {
      return "Held behind a speed or rate limit — raise the cap or traffic mode, then retry.";
    }
    const kind = failureKind({ errorCode, errorMessage, jobError });
    const tag = failureCategoryLabel(kind);
    const next = recoveryNextStep({ status: "error", errorCode, errorMessage })
      || formatRecoverableNextStep(errorCode);
    if (tag && next) return `${tag}: ${next}`;
    return next || tag || "Failed — use Retry if the link still works.";
  }
  return "";
}

// Embedded and page-level media hints, ordered so og/JSON-LD and on-page
 // players come before ordinary navigation. Shared with the extension collector.
export function collectEmbeddedMediaUrls({
  media = [],
  metaVideos = [],
  downloadHrefs = [],
  srcsetUrls = [],
  streamUrls = [],
} = {}) {
  const seen = new Set();
  const out = [];
  const push = (value) => {
    const url = String(value ?? "").trim();
    if (!url || url.startsWith("blob:") || url.startsWith("data:")) return;
    if (!(url.startsWith("magnet:") || /^https?:\/\//i.test(url) || /^ftps?:\/\//i.test(url))) {
      return;
    }
    if (seen.has(url)) return;
    seen.add(url);
    out.push(url);
  };
  for (const src of metaVideos) push(src);
  for (const src of media) push(src);
  for (const src of streamUrls) push(src);
  for (const src of downloadHrefs) push(src);
  for (const src of srcsetUrls) push(src);
  return out;
}

// What a page can hand over. Embedded media is listed first so a long run of
// navigation links does not bury the file that was actually on screen. The
// page itself is left out, and blob: or data: URLs are not downloads.
export function captureTargetsFromPage({
  pageUrl = "",
  links = [],
  media = [],
  metaVideos = [],
  downloadHrefs = [],
  srcsetUrls = [],
  streamUrls = [],
} = {}) {
  const page = String(pageUrl || "").split("#")[0];
  const seen = new Set();
  const out = [];
  const push = (value) => {
    const url = String(value ?? "").trim();
    if (!url || url.startsWith("blob:") || url.startsWith("data:")) return;
    if (!(url.startsWith("magnet:") || /^https?:\/\//i.test(url) || /^ftps?:\/\//i.test(url))) return;
    if (page && url.split("#")[0] === page) return;
    if (seen.has(url)) return;
    seen.add(url);
    out.push(url);
  };
  for (const src of collectEmbeddedMediaUrls({
    media, metaVideos, downloadHrefs, srcsetUrls, streamUrls,
  })) push(src);
  for (const href of links) push(href);
  return out;
}

// The row badge is for modifiers only; the state itself lives in the status
// cell. Scheduled and Merging already appear as the status line, so they are
// never repeated here — only Held / Stopped (and sibling modifiers elsewhere).
export function formatQueueScan(status, {
  stalled = false,
  slow = false,
  scheduled = false,
  queueStopped = false,
  scheduleHeld = false,
} = {}) {
  if (queueStopped && (status === "paused" || status === "waiting")) {
    return { key: "stopped", label: "Stopped" };
  }
  if (scheduleHeld && status === "paused") {
    return { key: "held", label: "Held" };
  }
  return { key: "", label: "" };
}

// Status line for a paused+held row. Chip carries Stopped/Held; only a named
// start time may print "Scheduled" here so the same word never appears twice.
export function heldStatusLabel({
  held = false,
  startHeld = false,
  queueStopped = false,
  scheduleWindowHeld = false,
  showBar = false,
  pct = 0,
} = {}) {
  if (!held) return "";
  if (startHeld) return "Scheduled";
  if (queueStopped || scheduleWindowHeld) {
    return showBar ? `${pct}% · Paused` : "Paused";
  }
  return "Scheduled";
}

// Split a filename so CSS can middle-ellipsis on the head while the tail
// (extension + short stem) stays fully visible at any column width.
export function splitNameForDisplay(raw, { minSplit = 20, tail = 12, extPad = 6 } = {}) {
  const name = String(raw || "");
  if (name.length <= minSplit) return { head: name, tail: "" };
  const dot = name.lastIndexOf(".");
  const ext = dot > 0 && dot < name.length - 1 ? name.slice(dot) : "";
  const keepTail = ext
    ? Math.min(Math.max(ext.length + extPad, tail), name.length - 4)
    : Math.min(tail, name.length - 4);
  if (keepTail <= 0 || keepTail >= name.length) return { head: name, tail: "" };
  return { head: name.slice(0, -keepTail), tail: name.slice(-keepTail) };
}

// Housekeeping that is about the whole queue, not only the rows under the
// pointer. Retry All stays hidden when the selection already is the only
// failure — Retry covers that. Labels match Download menu / tray verbs when
// menuAligned is set, so the status bar and the menu say the same thing.
export function housekeepingActions({
  failed = 0,
  failedSelected = 0,
  completed = 0,
  menuAligned = false,
} = {}) {
  const items = [];
  const failedN = Math.max(0, Number(failed) || 0);
  const selectedN = Math.max(0, Number(failedSelected) || 0);
  const doneN = Math.max(0, Number(completed) || 0);
  if (failedN > 1 || (failedN > 0 && selectedN < failedN)) {
    items.push({
      action: "retry-all",
      label: menuAligned ? "Retry Failed" : "Retry All Failed",
    });
  }
  if (doneN > 0) items.push({ action: "clear-completed", label: "Clear Completed" });
  return items;
}

export function desktopHousekeepingItems(counts = {}) {
  return housekeepingActions({ ...counts, menuAligned: true });
}

export function formatRestartResumeNote(sizeLabel) {
  const size = String(sizeLabel || "").trim();
  if (!size) return "";
  return `Resumed after a restart — ${size} were already on disk.`;
}

export function formatMediaOutputName({ title = "", ext = "" } = {}) {
  const base = String(title || "").trim() || "video";
  const kind = String(ext || "").replace(/^\./, "").trim();
  return kind ? `${base}.${kind}` : base;
}

// Split video and audio cannot become one file without ffmpeg. Said in the
// picker, where the missing qualities would otherwise just not be listed.
export function formatUnsupportedMerge({ canMerge = true, bestHeight = 0 } = {}) {
  if (canMerge) return "";
  const best = Number(bestHeight) || 0;
  const tail = best > 0 ? ` — up to ${best}p` : "";
  return (
    `Higher qualities here${tail} arrive as separate video and audio, ` +
    "and the ffmpeg that merges them isn't running — see Settings."
  );
}

export function formatUnplayableMediaNote() {
  return "Nothing on this page can be downloaded as a plain file — it's a live or segmented stream.";
}

export function formatPlaylistRuleNote(ruleId) {
  const id = String(ruleId || "");
  if (id === "best") return "Each video downloads at the tallest quality it has.";
  if (id === "audio") return "Sound only — the picture is left out.";
  const cap = Number(id);
  if (cap > 0) {
    return (
      `Each video downloads at the best quality up to ${cap}p. ` +
      "One with nothing that small still downloads, at its smallest."
    );
  }
  return "";
}

// What to do next, for a torrent whose status is not the whole story.
// Seeding and the queue already have their own sentences. Optional health
// fills the Weak / No peers cases Folx users expect beside the fact label.
export function formatTorrentNextStep(dl, health = null) {
  if (!dl || !isTorrentDownload(dl)) return "";
  if (dl.status === "error") {
    return "Retry adds it again when a magnet or URL is still on the row.";
  }
  const total = Number(dl.totalLength) || 0;
  // aria2 sends seeder as "true"/"false" strings; !"false" is false, so
  // compare explicitly rather than treating the field as a boolean.
  if (dl.status === "active" && total === 0 && dl.seeder !== "true") {
    return "Fetching metainfo — the file list appears once a peer answers.";
  }
  if (dl.status === "active" && isStalled(dl)) {
    return "Leave it running, or pause and resume to ask the trackers again.";
  }
  if (dl.status === "active" && isSlowDownload(dl)) {
    return "Leave it running, or raise the traffic mode if a cap is holding it back.";
  }
  const label = health?.label || "";
  if (dl.status === "active" && (label === "Weak" || label === "No peers")) {
    return "Leave it running, or pause and resume to ask the trackers again.";
  }
  if (dl.status === "seeding") {
    return "Stop Seeding on the row when you are done sharing.";
  }
  if (dl.status === "paused") {
    return "Resume when you are ready — file priorities still apply.";
  }
  return "";
}

export function formatTorrentHealthNote(dl, health) {
  if (!dl || !isTorrentDownload(dl) || !health) return "";
  const state = formatTorrentStateMessage(dl);
  const next = formatTorrentNextStep(dl, health);
  const head = health.label
    ? `${health.label} — ${health.title}`
    : health.title || "";
  return [head, state, next].filter(Boolean).filter((text, i, all) => all.indexOf(text) === i).join(" ");
}

// aria2 does not say which tracker answered. A connected peer is still the
// only evidence the announce list is doing anything.
export function formatTrackerSummary(peerCount, trackerCount) {
  const n = Math.max(0, Number(trackerCount) || 0);
  if (!n) return "No trackers were announced.";
  const state = trackerStatus(peerCount);
  if (state === "Working") {
    return `${n} tracker${n === 1 ? "" : "s"} · a peer is connected, so the list is reaching someone.`;
  }
  return `${n} tracker${n === 1 ? "" : "s"} · none have a peer connected yet.`;
}

// ── JDownloader parity items 4–7 ─────────────────────────────────────────
// Site rules sit beside logins: credentials stay in netrc/headers; these
// only shape how a URL is added. Grab jobs and templates share one shape so
// a saved link set can be re-run by hand or on a schedule.

function hostOfUrl(url) {
  try {
    return new URL(String(url || "").trim()).hostname.replace(/\.+$/, "").toLowerCase();
  } catch {
    return "";
  }
}

export function normalizeSiteHost(value) {
  const raw = String(value || "").trim();
  if (!raw) return "";
  try {
    const withScheme = /^[a-z][a-z0-9+.-]*:/i.test(raw) ? raw : `https://${raw}`;
    return new URL(withScheme).hostname.replace(/\.+$/, "").toLowerCase();
  } catch {
    return raw.replace(/^www\./i, "").replace(/\/.*$/, "").toLowerCase();
  }
}

export function siteRuleFor(url, rules = []) {
  const host = hostOfUrl(url);
  if (!host) return null;
  const list = Array.isArray(rules) ? rules : [];
  const exact = list.find((rule) => normalizeSiteHost(rule?.host) === host);
  if (exact) return exact;
  return list.find((rule) => {
    const wanted = normalizeSiteHost(rule?.host);
    return wanted && (host === wanted || host.endsWith(`.${wanted}`));
  }) || null;
}

export function applySiteRuleOptions(baseOptions = {}, rule = null) {
  if (!rule) return { ...baseOptions };
  const options = { ...baseOptions };
  const referrer = String(rule.referrer || "").trim();
  if (referrer && !options.referer) options.referer = referrer;
  const dir = String(rule.defaultDir || "").trim();
  if (dir && !options.dir) options.dir = dir;
  if (rule.alwaysQueue) options.pause = "true";
  const extra = (rule.extraHeaders || [])
    .map((line) => String(line || "").trim())
    .filter(Boolean);
  if (extra.length) {
    const existing = Array.isArray(options.header) ? options.header : [];
    options.header = [...existing, ...extra];
  }
  return options;
}

export function formatSiteRuleSummary(rule) {
  if (!rule) return "";
  const bits = [];
  if (rule.referrer) bits.push("referrer");
  const headers = (rule.extraHeaders || []).filter(Boolean).length;
  if (headers) bits.push(headers === 1 ? "1 header" : `${headers} headers`);
  if (rule.defaultDir) bits.push("folder");
  if (rule.alwaysQueue) bits.push("queue");
  if (rule.qualityRule) bits.push(`quality ${rule.qualityRule}`);
  if (rule.packagePrefix) bits.push("package name");
  return bits.length ? bits.join(" · ") : "No overrides yet";
}

export function moveGidsToPackage(packageList, gids, targetId, { name = "", now = Date.now() } = {}) {
  const moving = [...new Set((gids || []).map(String).filter(Boolean))];
  let packages = (packageList || [])
    .map((pkg) => ({
      id: pkg.id,
      name: pkg.name || "Package",
      gids: (pkg.gids || []).map(String),
      createdAt: Number(pkg.createdAt) || 0,
    }))
    .filter((pkg) => pkg.id);

  for (const pkg of packages) {
    pkg.gids = pkg.gids.filter((gid) => !moving.includes(gid));
  }

  if (targetId === null || targetId === "") {
    return packages.filter((pkg) => pkg.gids.length > 0);
  }

  let target = packages.find((pkg) => pkg.id === targetId);
  if (!target) {
    target = {
      id: targetId === "new" ? newPackageId(now) : String(targetId),
      name: String(name || "Package"),
      gids: [],
      createdAt: Number(now) || Date.now(),
    };
    packages = [target, ...packages];
  } else if (name) {
    target.name = String(name);
  }
  target.gids = [...new Set([...target.gids, ...moving])];
  return packages.filter((pkg) => pkg.gids.length > 0);
}

export function packageExportPayload({ name = "", urls = [], createdAt = Date.now() } = {}) {
  const entries = (urls || []).map((row) => {
    if (typeof row === "string") return { url: row };
    const url = String(row?.url || "").trim();
    if (!url) return null;
    const out = String(row.out || "").trim();
    const dir = String(row.dir || "").trim();
    return {
      url,
      ...(out ? { out } : {}),
      ...(dir ? { dir } : {}),
    };
  }).filter(Boolean);
  return {
    version: 1,
    name: String(name || "Package"),
    urls: entries,
    createdAt: Number(createdAt) || Date.now(),
  };
}

export function packageExportText(payload) {
  const rows = payload?.urls || [];
  return rows.map((row) => (typeof row === "string" ? row : row.url)).filter(Boolean).join("\n");
}

export function parseLinkListText(text) {
  const seen = new Set();
  const urls = [];
  for (const raw of String(text || "").split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const token = line.split(/\s+/)[0];
    if (!(token.startsWith("magnet:") || /^https?:\/\//i.test(token) || /^ftps?:\/\//i.test(token))) {
      continue;
    }
    if (seen.has(token)) continue;
    seen.add(token);
    urls.push(token);
  }
  return urls;
}

export function normalizeGrabJob(raw = {}) {
  const urls = Array.isArray(raw.urls)
    ? raw.urls.map((u) => String(u || "").trim()).filter(Boolean)
    : [];
  return {
    id: String(raw.id || newPackageId()),
    name: String(raw.name || "Grab").trim() || "Grab",
    urls,
    enabled: raw.enabled !== false,
    every: raw.every === "weekly" ? "weekly" : "daily",
    atMinute: Math.max(0, Math.min(24 * 60 - 1, Number(raw.atMinute) || 0)),
    weekday: Math.max(0, Math.min(6, Number(raw.weekday) || 0)),
    packageName: String(raw.packageName || "").trim(),
    lastRunAt: Number(raw.lastRunAt) || 0,
  };
}

export function grabJobSummary(job) {
  const row = normalizeGrabJob(job);
  const n = row.urls.length;
  const links = n === 1 ? "1 link" : `${n} links`;
  const hh = String(Math.floor(row.atMinute / 60)).padStart(2, "0");
  const mm = String(row.atMinute % 60).padStart(2, "0");
  const when = row.every === "weekly"
    ? `weekly · ${["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][row.weekday]} ${hh}:${mm}`
    : `daily · ${hh}:${mm}`;
  const state = row.enabled ? when : `paused · ${when}`;
  return `${links} · ${state}`;
}

export function grabJobDue(job, { now = new Date(), lastRunAt } = {}) {
  const row = normalizeGrabJob(job);
  if (!row.enabled || !row.urls.length) return false;
  const stamp = lastRunAt == null ? row.lastRunAt : Number(lastRunAt) || 0;
  const current = now instanceof Date ? now : new Date(now);
  if (Number.isNaN(current.getTime())) return false;
  if (row.every === "weekly" && current.getDay() !== row.weekday) return false;
  const minute = current.getHours() * 60 + current.getMinutes();
  if (minute < row.atMinute) return false;
  if (!stamp) return true;
  const last = new Date(stamp);
  if (Number.isNaN(last.getTime())) return true;
  if (row.every === "daily") {
    return last.toDateString() !== current.toDateString();
  }
  // Weekly: due once the most recent weekday+time has passed without a run.
  const due = new Date(current);
  due.setSeconds(0, 0);
  due.setHours(Math.floor(row.atMinute / 60), row.atMinute % 60, 0, 0);
  while (due.getDay() !== row.weekday) due.setDate(due.getDate() - 1);
  return last.getTime() < due.getTime();
}

export function normalizeTemplate(raw = {}) {
  const urls = Array.isArray(raw.urls)
    ? raw.urls.map((row) => {
      if (typeof row === "string") return { url: row };
      const url = String(row?.url || "").trim();
      if (!url) return null;
      return {
        url,
        ...(row.out ? { out: String(row.out) } : {}),
        ...(row.dir ? { dir: String(row.dir) } : {}),
      };
    }).filter(Boolean)
    : [];
  return {
    id: String(raw.id || newPackageId()),
    name: String(raw.name || "Template").trim() || "Template",
    urls,
    createdAt: Number(raw.createdAt) || Date.now(),
  };
}

export function templateSummary(template) {
  const row = normalizeTemplate(template);
  const n = row.urls.length;
  return n === 1 ? "1 saved link" : `${n} saved links`;
}

export function rememberedQualityRule(stored, fallback = "best") {
  const value = String(stored || "").trim();
  if (!value) return fallback;
  if (value === "best" || value === "audio") return value;
  const cap = Number(value);
  return Number.isFinite(cap) && cap > 0 ? String(cap) : fallback;
}

// The welcome sheet introduces the same four folders Settings starts with.
// An empty list is those four. A list the user already saved is named as
// they left it, so "Set up Garia again" does not describe folders they renamed.
const STARTER_CATEGORY_NAMES = ["Video", "Music", "Documents", "Archives"];

function categoryNames(categories) {
  return (Array.isArray(categories) ? categories : [])
    .map((cat) => String(cat?.name ?? "").trim())
    .filter(Boolean);
}

function sameNameList(a, b) {
  return a.length === b.length && a.every((name, i) => name === b[i]);
}

function joinNames(names) {
  if (names.length <= 1) return names[0] || "";
  if (names.length === 2) return `${names[0]} and ${names[1]}`;
  return `${names.slice(0, -1).join(", ")}, and ${names[names.length - 1]}`;
}

export function formatSetupCategoryHint(categories) {
  const custom = categoryNames(categories);
  const names = custom.length ? custom : STARTER_CATEGORY_NAMES;
  const listed = joinNames(names);
  const intro = sameNameList(names, STARTER_CATEGORY_NAMES)
    ? `${listed} to start — rename them, add a site, or make your own in Settings.`
    : `${listed} — the folders you set up. Change them in Settings.`;
  return `${intro} Everything else stays in the download folder.`;
}

// Off keeps whatever was saved. On with an empty list installs the starters
// the caller already uses for Settings, copied so that list is not shared.
export function setupCategoriesPatch({ enabled = false, categories, starters } = {}) {
  const list = Array.isArray(categories) ? categories : [];
  if (!enabled) return { smartFolders: false, categories: list };
  if (list.length) return { smartFolders: true, categories: list };
  const seed = (Array.isArray(starters) ? starters : []).map((cat) => ({
    ...cat,
    extensions: Array.isArray(cat?.extensions) ? [...cat.extensions] : [],
  }));
  return { smartFolders: true, categories: seed };
}

export function packageMenuExtras({
  samePackage = false,
  hasPackages = false,
  selected = 0,
} = {}) {
  const items = [];
  const n = Math.max(0, Number(selected) || 0);
  if (n > 0 && (samePackage || hasPackages)) {
    items.push({ action: "move-package", label: "Move to Package…" });
  }
  if (samePackage) {
    items.push({ action: "ungroup-package", label: "Remove from Package" });
    items.push({ action: "copy-package-urls", label: "Copy Package URLs" });
    items.push({ action: "save-package-template", label: "Save as Template" });
  } else if (n > 1) {
    items.push({ action: "new-package", label: "New Package from Selection" });
  }
  return items;
}

// ── Folx parity: organization + queue/scheduler (§5–§6) ──────────────────
// Tags and saved destinations live beside packages: aria2 still owns the
// download; the labels and folder presets are app-side so bulk organize and
// the row menu can reuse one shape. Queue group meta keeps section headers,
// sidebar filters, and scan chips on the same Active/Queued/Paused/Seeding
// words Folx users scan for.

export function normalizeTag(value) {
  return String(value ?? "")
    .trim()
    .replace(/\s+/g, " ")
    .slice(0, 40);
}

export function parseTagList(text) {
  const seen = new Set();
  const out = [];
  for (const part of String(text || "").split(/[,;\n]+/)) {
    const tag = normalizeTag(part);
    if (!tag) continue;
    const key = tag.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(tag);
  }
  return out;
}

export function tagSummary(tags) {
  const list = (Array.isArray(tags) ? tags : [])
    .map(normalizeTag)
    .filter(Boolean);
  if (!list.length) return "";
  if (list.length === 1) return list[0];
  if (list.length === 2) return `${list[0]}, ${list[1]}`;
  return `${list[0]} +${list.length - 1}`;
}

export function tagsOfGid(tagMap, gid) {
  const key = String(gid || "");
  if (!key || !tagMap || typeof tagMap !== "object") return [];
  const raw = tagMap instanceof Map ? tagMap.get(key) : tagMap[key];
  return parseTagList(Array.isArray(raw) ? raw.join(",") : raw);
}

// mode: "set" replaces, "add" unions, "remove" drops the named tags.
export function setTagsOnMap(tagMap, gids, tags, mode = "set") {
  const next = tagMap instanceof Map
    ? new Map(tagMap)
    : new Map(Object.entries(tagMap || {}));
  const wanted = parseTagList(Array.isArray(tags) ? tags.join(",") : tags);
  const drop = new Set(wanted.map((t) => t.toLowerCase()));
  for (const gid of gids || []) {
    const key = String(gid || "");
    if (!key) continue;
    const current = tagsOfGid(next, key);
    let list;
    if (mode === "add") {
      const seen = new Set(current.map((t) => t.toLowerCase()));
      list = current.slice();
      for (const tag of wanted) {
        const low = tag.toLowerCase();
        if (seen.has(low)) continue;
        seen.add(low);
        list.push(tag);
      }
    } else if (mode === "remove") {
      list = current.filter((t) => !drop.has(t.toLowerCase()));
    } else {
      list = wanted;
    }
    if (list.length) next.set(key, list);
    else next.delete(key);
  }
  return next;
}

export function filterGidsByTag(tagMap, tag) {
  const wanted = normalizeTag(tag).toLowerCase();
  if (!wanted) return [];
  const entries = tagMap instanceof Map
    ? [...tagMap.entries()]
    : Object.entries(tagMap || {});
  return entries
    .filter(([, tags]) => parseTagList(Array.isArray(tags) ? tags.join(",") : tags)
      .some((t) => t.toLowerCase() === wanted))
    .map(([gid]) => String(gid));
}

export function newDestinationId(now = Date.now()) {
  const stamp = Number(now) || Date.now();
  return `dest-${stamp.toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

export function normalizeDestination(raw = {}) {
  const path = String(raw.path || raw.dir || "").trim().replace(/\/+$/, "");
  const name = String(raw.name || "").trim() || (path ? path.split("/").pop() : "") || "Folder";
  if (!path && !raw.id) {
    return { id: "", name: "", path: "" };
  }
  return {
    id: String(raw.id || newDestinationId()),
    name: name.slice(0, 60),
    path,
  };
}

export function destinationSummary(dest) {
  const row = normalizeDestination(dest);
  if (!row.path) return row.name || "";
  if (!row.name || row.name === row.path.split("/").pop()) return row.path;
  return `${row.name} — ${row.path}`;
}

// Absolute paths win. Relative ones hang under the download folder so a
// saved "Video" pattern and a category folder read the same way.
export function applyDestinationChoice(baseDir, pattern) {
  const base = String(baseDir || "").replace(/\/+$/, "");
  const dest = typeof pattern === "string"
    ? normalizeDestination({ path: pattern })
    : normalizeDestination(pattern);
  const folder = dest.path;
  if (!folder) return base;
  if (folder.startsWith("/")) return folder.replace(/\/+$/, "");
  return base ? `${base}/${folder}` : folder;
}

export function containingFolderOf({ dir = "", path = "" } = {}) {
  const file = String(path || "").trim();
  if (file) {
    const i = file.lastIndexOf("/");
    if (i > 0) return file.slice(0, i);
    if (i === 0) return "/";
  }
  return String(dir || "").replace(/\/+$/, "");
}

export async function revealPath(path, reveal, onFailure) {
  if (!path) {
    onFailure(new Error("No file path is available yet."));
    return;
  }
  if (typeof reveal !== "function") {
    onFailure(new Error("The system file manager is unavailable."));
    return;
  }
  try {
    await reveal(path);
  } catch (err) {
    onFailure(err);
  }
}

// Menu verbs for Folx-style organize. Categories and destinations are gated
// by whether the caller has any to offer; tags are always available once a
// row is selected so a first tag can be typed without a Settings trip.
export function organizeMenuExtras({
  hasCategories = false,
  hasDestinations = false,
  canOpenContaining = false,
  selected = 0,
  hasTagsOnSelection = false,
} = {}) {
  const items = [];
  const n = Math.max(0, Number(selected) || 0);
  if (n < 1) return items;
  if (canOpenContaining) {
    items.push({ action: "open-containing", label: "Open Containing Folder" });
  }
  if (hasCategories) {
    items.push({ action: "set-category", label: "Set Category…" });
    items.push({ action: "clear-category", label: "Use Download Folder" });
  }
  if (hasDestinations) {
    items.push({ action: "set-destination", label: "Move to Saved Folder…" });
  }
  items.push({ action: "add-tag", label: n > 1 ? "Add Tag to Selection…" : "Add Tag…" });
  if (hasTagsOnSelection) {
    items.push({ action: "remove-tag", label: "Remove Tag…" });
    items.push({ action: "clear-tags", label: "Clear Tags" });
  }
  return items;
}

// One dictionary for section headers, sidebar titles, and scan chips so
// Active stays Active everywhere — Folx users scan those four words first.
export function queueGroupMeta(status) {
  const key = String(status || "");
  const groups = {
    active: {
      key: "active",
      sectionLabel: "Active",
      sidebarFilter: "active",
      sidebarTitle: "Active",
      scanKey: "active",
    },
    merging: {
      key: "merging",
      sectionLabel: "Merging",
      sidebarFilter: "active",
      sidebarTitle: "Active",
      scanKey: "merging",
    },
    seeding: {
      key: "seeding",
      sectionLabel: "Seeding",
      sidebarFilter: "seeding",
      sidebarTitle: "Seeding",
      scanKey: "seeding",
    },
    waiting: {
      key: "waiting",
      sectionLabel: "Queued",
      sidebarFilter: "waiting",
      sidebarTitle: "Queued",
      scanKey: "queued",
    },
    paused: {
      key: "paused",
      sectionLabel: "Paused",
      sidebarFilter: "paused",
      sidebarTitle: "Paused",
      scanKey: "paused",
    },
    error: {
      key: "error",
      sectionLabel: "Failed",
      sidebarFilter: "error",
      sidebarTitle: "Failed",
      scanKey: "failed",
    },
    complete: {
      key: "complete",
      sectionLabel: "Completed",
      sidebarFilter: "complete",
      sidebarTitle: "Completed",
      scanKey: "done",
    },
    removed: {
      key: "removed",
      sectionLabel: "Removed",
      // Keep "removed" (not "all"): sidebarViewOf feeds the poll tally, and
      // tally.all is already pre-seeded to the list length — mapping removed
      // rows to "all" would increment that badge a second time.
      sidebarFilter: "removed",
      sidebarTitle: "Removed",
      scanKey: "removed",
    },
  };
  return groups[key] || {
    key,
    sectionLabel: key || "Downloads",
    sidebarFilter: key || "all",
    sidebarTitle: key || "Downloads",
    scanKey: key,
  };
}

export function scheduledQueueRows(downloads, { heldGids, starts } = {}) {
  const held = heldGids instanceof Set
    ? heldGids
    : new Set((heldGids || []).map(String));
  const startMap = starts && typeof starts === "object" ? starts : {};
  const rows = [];
  for (const dl of downloads || []) {
    const gid = String(dl?.gid || "");
    if (!gid) continue;
    const at = Number(startMap[gid]) || 0;
    const isHeld = held.has(gid) || at > 0;
    if (!isHeld) continue;
    rows.push({
      gid,
      name: String(dl.name || dl.bittorrent?.info?.name || "").trim(),
      status: String(dl.status || ""),
      startAt: at,
      reason: at > 0 ? "start-at" : "held",
    });
  }
  return rows.sort((a, b) => {
    if (a.startAt && b.startAt) return a.startAt - b.startAt;
    if (a.startAt) return -1;
    if (b.startAt) return 1;
    return a.gid.localeCompare(b.gid);
  });
}

export function scheduleReviewSummary(rows, {
  windowEnabled = false,
  windowOpen = false,
  windowLabel = "",
  queueStopped = false,
} = {}) {
  const list = rows || [];
  const n = list.length;
  const bits = [];
  if (queueStopped) bits.push("Queue stopped");
  if (windowEnabled) {
    bits.push(windowOpen
      ? (windowLabel ? `Window open until ${windowLabel}` : "Window open")
      : (windowLabel ? `Window shut until ${windowLabel}` : "Window shut"));
  }
  if (n === 0) {
    return {
      count: 0,
      label: bits.length ? bits.join(" · ") : "Nothing scheduled",
      title: bits.length
        ? `${bits.join(". ")}. Held start times survive a relaunch.`
        : "No downloads are held for a start time or the schedule window.",
    };
  }
  const noun = n === 1 ? "1 held" : `${n} held`;
  const label = bits.length ? `${noun} · ${bits.join(" · ")}` : noun;
  return {
    count: n,
    label,
    title: `${noun} download${n === 1 ? "" : "s"}. Start times and the queue stop survive a relaunch.`,
  };
}

// Extra multi-select verbs when the selection mixes states Folx users tidy
// together — pause/resume discovery beyond the primary Pause/Resume items.
export function queueBulkExtras({
  selected = 0,
  active = 0,
  waiting = 0,
  paused = 0,
  seeding = 0,
  completed = 0,
  failed = 0,
} = {}) {
  const items = [];
  const n = Math.max(0, Number(selected) || 0);
  if (n < 2) return items;
  const moving = (Number(active) || 0) + (Number(waiting) || 0);
  const held = Number(paused) || 0;
  if (moving > 0 && held > 0) {
    items.push({ action: "stop", label: "Pause Active in Selection" });
    items.push({ action: "resume", label: "Resume Paused in Selection" });
  }
  if ((Number(seeding) || 0) > 0 && n > (Number(seeding) || 0)) {
    items.push({ action: "unseed", label: "Stop Seeding in Selection" });
  }
  if ((Number(completed) || 0) > 0 && (Number(completed) || 0) < n) {
    items.push({ action: "clear-selected-completed", label: "Clear Completed in Selection" });
  }
  if ((Number(failed) || 0) > 0 && (Number(failed) || 0) < n) {
    items.push({ action: "retry", label: "Retry Failed in Selection" });
  }
  return items;
}

// ── Folx parity §7–§9: torrent depth, capture/quality, desktop discoverability ──

export function torrentFileName(file) {
  const path = String(file?.path || file?.name || "").trim();
  if (!path) return "";
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

export function torrentFileExt(file) {
  const name = torrentFileName(file);
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

// Filter a multi-file torrent list so large sets stay manageable. selectedOnly
// uses the current checkbox draft when provided, otherwise aria2's selected.
export function torrentFileFilter(files, {
  query = "",
  ext = "",
  selectedOnly = false,
  selectedIndices = null,
} = {}) {
  const needle = String(query || "").trim().toLowerCase();
  const wantExt = String(ext || "").trim().toLowerCase().replace(/^\./, "");
  const checked = selectedIndices instanceof Set
    ? selectedIndices
    : Array.isArray(selectedIndices)
      ? new Set(selectedIndices.map(Number))
      : null;
  return (files || []).filter((file) => {
    const index = Number(file?.index);
    if (selectedOnly) {
      if (checked) {
        if (!checked.has(index)) return false;
      } else if (isFalseSelection(file?.selected)) {
        return false;
      }
    }
    if (wantExt && torrentFileExt(file) !== wantExt) return false;
    if (!needle) return true;
    const path = String(file?.path || "").toLowerCase();
    const name = torrentFileName(file).toLowerCase();
    return name.includes(needle) || path.includes(needle);
  });
}

export function normalizeBulkPriorityAction(raw) {
  const value = String(raw || "").trim().toLowerCase();
  if (!value) return "";
  if (value.startsWith("all-") || value.startsWith("checked-")) return value;
  if (FILE_PRIORITY_TIERS.includes(value)) return `all-${value}`;
  return "";
}

// Full Folx-style bulk bar: every map key, gated on whether anything is checked.
export function torrentBulkPriorityActions({
  checkedCount = 0,
  fileCount = 0,
} = {}) {
  const files = Math.max(0, Number(fileCount) || 0);
  if (files < 2) return [];
  const items = [
    { action: "all-high", label: "All → High" },
    { action: "all-normal", label: "All → Normal" },
    { action: "all-low", label: "All → Low" },
    { action: "all-off", label: "All → Off" },
  ];
  const checked = Math.max(0, Number(checkedCount) || 0);
  if (checked > 0) {
    items.push(
      { action: "checked-high", label: "Checked → High" },
      { action: "checked-normal", label: "Checked → Normal" },
      { action: "checked-low", label: "Checked → Low" },
      { action: "checked-off", label: "Checked → Off" },
    );
  }
  return items;
}

export function qualityChoiceKind(choice) {
  if (!choice) return "";
  if (choice.kind) return String(choice.kind);
  const label = String(choice.label || "").toLowerCase();
  if (label === "audio" || choice.audioOnly) return "audio";
  const formats = Array.isArray(choice.formats) ? choice.formats : [];
  if (formats.length >= 2) return "merge";
  if (choice.fallback) return "fallback";
  if (formats.length === 1) return "complete";
  const detail = String(choice.detail || "").toLowerCase();
  if (detail.includes("merged") || detail.includes("video + audio")) return "merge";
  if (detail.includes("sound only")) return "audio";
  if (detail.includes("fallback")) return "fallback";
  return "complete";
}

export function formatQualityChoiceDetail({
  kind = "",
  ext = "",
  note = "",
  bitrate = 0,
} = {}) {
  const bits = [];
  const container = String(ext || "").trim();
  if (container) bits.push(container.toUpperCase());
  if (kind === "merge") bits.push("video + audio, merged");
  else if (kind === "audio") bits.push("sound only");
  else if (kind === "fallback") bits.push("fallback");
  else bits.push("one file");
  if (Number(bitrate) > 0) bits.push(`${Math.round(Number(bitrate))} kbps`);
  if (note) bits.push(String(note));
  return bits.filter(Boolean).join(" · ");
}

export function formatMediaRowExplain({
  title = "",
  ext = "",
  kind = "",
  height = 0,
} = {}) {
  const name = formatMediaOutputName({ title, ext });
  const kindWord = kind === "merge" ? "merged"
    : kind === "audio" ? "audio only"
      : kind === "fallback" ? "fallback"
        : kind === "complete" ? "one file"
          : "";
  const res = Number(height) > 0 ? `${Number(height)}p` : "";
  return [name, res, kindWord].filter(Boolean).join(" · ");
}

// ── uGet parity ──────────────────────────────────────────────────────────
// Sequence batches, clipboard extension filters, quiet capture, and mirror
// URIs are the bits of uGet's batch/intake workflow that still sat outside
// the JDownloader-shaped packages and review sheet.

// uGet-style numeric range inside a URL: file[01-10].zip or img[1:5].jpg.
// Padding follows the start token's width when either side has a leading zero.
const SEQUENCE_RE = /\[(\d+)([-:])(\d+)\]/;

export function parseUrlSequence(pattern) {
  const text = String(pattern || "").trim();
  const match = text.match(SEQUENCE_RE);
  if (!match) return null;
  const startRaw = match[1];
  const endRaw = match[3];
  const start = Number(startRaw);
  const end = Number(endRaw);
  if (!Number.isFinite(start) || !Number.isFinite(end)) return null;
  const pad = /^0\d/.test(startRaw) || /^0\d/.test(endRaw)
    ? Math.max(startRaw.length, endRaw.length)
    : 0;
  const step = start <= end ? 1 : -1;
  const count = Math.abs(end - start) + 1;
  return {
    pattern: text,
    start,
    end,
    pad,
    count,
    index: match.index,
    length: match[0].length,
    step,
  };
}

export function expandUrlSequence(pattern, { max = 200 } = {}) {
  const info = parseUrlSequence(pattern);
  if (!info) return [];
  const limit = Math.max(1, Math.min(Number(max) || 200, 500));
  if (info.count > limit) return [];
  const out = [];
  for (let n = info.start; ; n += info.step) {
    const token = info.pad > 0
      ? String(Math.abs(n)).padStart(info.pad, "0")
      : String(n);
    out.push(
      info.pattern.slice(0, info.index) + token + info.pattern.slice(info.index + info.length),
    );
    if (n === info.end) break;
  }
  return out;
}

export function urlSequenceHint(pattern) {
  const info = parseUrlSequence(pattern);
  if (!info) return "";
  if (info.count > 200) {
    return `That sequence is ${info.count} URLs — narrow the range (200 max) before expanding.`;
  }
  const all = expandUrlSequence(pattern);
  const first = all[0] || "";
  const last = all.at(-1) || "";
  const firstName = first.split("/").pop() || first;
  const lastName = last.split("/").pop() || last;
  if (info.count === 1) return `One URL: ${firstName}`;
  return `${info.count} URLs, from ${firstName} to ${lastName}.`;
}

// Empty list means "every known file extension" — the caller keeps the
// built-in set. A non-empty list is the uGet clipboard-monitor filter.
export function parseClipboardExtensions(text) {
  const raw = String(text ?? "");
  if (!raw.trim()) return [];
  const seen = new Set();
  const out = [];
  for (const part of raw.split(/[\s,;]+/)) {
    const ext = part.replace(/^\./, "").trim().toLowerCase();
    if (!ext || !/^[a-z0-9]{1,10}$/.test(ext)) continue;
    if (seen.has(ext)) continue;
    seen.add(ext);
    out.push(ext);
  }
  return out;
}

export function clipboardExtensionAllowed(url, allowed = []) {
  const list = Array.isArray(allowed) ? allowed : parseClipboardExtensions(allowed);
  if (!list.length) return true;
  const text = String(url || "").trim();
  if (/^magnet:/i.test(text)) return true;
  const ext = extensionOfUrl(text);
  if (!ext) return false;
  return list.includes(ext);
}

export function filterClipboardUrls(urls, allowed = []) {
  return (urls || []).filter((url) => clipboardExtensionAllowed(url, allowed));
}

// Alternate sources for one file. aria2 merges them as multi-source URIs.
export function parseMirrorUrls(text, primary = "") {
  const main = String(primary || "").trim();
  const seen = new Set(main ? [main] : []);
  const out = [];
  for (const raw of String(text || "").split(/\s+/)) {
    const token = raw.replace(/^[<"'“‘]+|[>"'”’,]+$/g, "").trim();
    if (!(token.startsWith("http://") || token.startsWith("https://")
      || token.startsWith("ftp://") || token.startsWith("ftps://"))) {
      continue;
    }
    if (seen.has(token)) continue;
    seen.add(token);
    out.push(token);
  }
  return out;
}

export function quietCaptureSkipsConfirm(quietMode, confirmCapture) {
  if (quietMode === true) return true;
  return confirmCapture === false;
}

export function findCategoryById(categories, id) {
  const wanted = String(id || "").trim();
  if (!wanted) return null;
  return (Array.isArray(categories) ? categories : []).find((cat) => cat?.id === wanted) || null;
}

// Quiet mode can pin captures to one category folder without turning on
// smart folders. Empty quietCategoryId keeps the normal fallback dir.
// ── Magnets ──────────────────────────────────────────────────────────────
// aria2 turns one magnet into two downloads: a metadata fetch named
// `[METADATA]…`, then a new gid for the torrent. `followedBy` on the metadata
// gid and `following` on the torrent gid are the only link. The list shows
// one row for the whole life of that magnet.

export function followedByGids(dl) {
  const raw = dl?.followedBy;
  if (raw == null || raw === "") return [];
  const list = Array.isArray(raw) ? raw : String(raw).split(/\s+/);
  return list.map((gid) => String(gid || "").trim()).filter(Boolean);
}

export function followingGid(dl) {
  const raw = dl?.following;
  if (raw == null || raw === "") return "";
  if (Array.isArray(raw)) return String(raw[0] || "").trim();
  return String(raw).trim();
}

function fileLeaf(dl) {
  const path = String(dl?.files?.[0]?.path || "");
  if (path) return path.split("/").pop() || path;
  return "";
}

function hasTorrentInfo(dl) {
  const name = String(dl?.bittorrent?.info?.name || "");
  return Boolean(name) && !name.startsWith("[METADATA]");
}

// A magnet URI aria2 actually stored on the download, not one rebuilt from
// an info hash. Rebuilding would make every torrent look like a magnet.
export function explicitMagnetUri(dl) {
  const remembered = String(dl?.magnetUri || "");
  if (remembered.startsWith("magnet:")) return remembered;
  for (const file of dl?.files || []) {
    for (const entry of file?.uris || []) {
      const uri = String(entry?.uri || "");
      if (uri.startsWith("magnet:")) return uri;
    }
  }
  return "";
}

export function magnetUriOf(dl) {
  const explicit = explicitMagnetUri(dl);
  if (explicit) return explicit;
  const hash = String(dl?.infoHash || "").trim().toLowerCase();
  if (/^[a-f0-9]{40}$/.test(hash) || /^[a-z2-7]{32}$/.test(hash)) {
    return `magnet:?xt=urn:btih:${hash}`;
  }
  return "";
}

// The name the row shows before the torrent itself has one: `dn`, else the
// info hash, else the metadata filename with aria2's prefix taken off.
export function magnetDisplayName(dl) {
  const bt = String(dl?.bittorrent?.info?.name || "");
  if (bt && !bt.startsWith("[METADATA]")) return bt;
  const uri = explicitMagnetUri(dl) || magnetUriOf(dl);
  if (uri.startsWith("magnet:")) {
    try {
      const dn = new URL(uri).searchParams.get("dn");
      if (dn) return dn;
    } catch { /* a magnet that is not a URL still has the hash below */ }
    const hash = (uri.match(/btih:([a-z0-9]+)/i) || [])[1];
    if (hash) return hash.toLowerCase();
  }
  let leaf = fileLeaf(dl).replace(/\.torrent$/i, "");
  if (leaf.startsWith("[METADATA]")) leaf = leaf.slice("[METADATA]".length).trim();
  if (leaf) {
    const spaced = leaf.replace(/\+/g, " ");
    try { return decodeURIComponent(spaced); } catch { return spaced; }
  }
  const hash = String(dl?.infoHash || "").trim().toLowerCase();
  return hash || "Magnet";
}

// The metadata gid, not the torrent it spawns. A finished `[METADATA]…torrent`
// with no magnet URI is the stray row a session restore can bring back.
export function isMetadataParent(dl) {
  if (!dl) return false;
  if (followedByGids(dl).length) return true;
  const leaf = fileLeaf(dl);
  const metaFile = leaf.startsWith("[METADATA]") && /\.torrent$/i.test(leaf);
  if (metaFile) return true;
  if (!explicitMagnetUri(dl) || hasTorrentInfo(dl)) return false;
  const realFile = (dl.files || []).some((file) => {
    const base = String(file?.path || "").split("/").pop() || "";
    return base && !base.startsWith("[METADATA]") && !/\.torrent$/i.test(base);
  });
  return !realFile;
}

// Metadata finishing is aria2 moving on, not a file landing. The torrent's
// own complete/seeding transition is the one worth announcing.
export function announcesCompletion(dl) {
  if (!dl || dl.fetchingMetadata) return false;
  if (followedByGids(dl).length) return false;
  if (isMetadataParent(dl) && (dl.status === "complete" || dl.status === "removed")) return false;
  return dl.status === "complete" || dl.status === "seeding";
}

function presentMagnetRow(dl, parent) {
  const waitingForChild = followedByGids(dl).length > 0;
  const metadata = !parent && isMetadataParent(dl) && !hasTorrentInfo(dl);
  const fetching = waitingForChild || (metadata && dl.status !== "error");
  const magnetUri = explicitMagnetUri(parent) || explicitMagnetUri(dl) || (fetching || metadata ? magnetUriOf(dl) : "");
  const out = { ...dl };
  if (magnetUri) out.magnetUri = magnetUri;
  if (parent?.gid && parent.gid !== dl.gid) out.metadataGid = parent.gid;
  else if (fetching || metadata) out.metadataGid = dl.gid;
  else if (followingGid(dl)) out.metadataGid = followingGid(dl);
  // Never show aria2's `[METADATA]` filename, including when the fetch failed.
  if (fetching || metadata) out.displayName = magnetDisplayName(parent || dl);
  if (fetching) {
    out.fetchingMetadata = true;
    // The `[METADATA]` file is a few kilobytes of torrent, not the download.
    out.totalLength = "0";
    out.completedLength = "0";
    if (out.status === "complete" || out.status === "removed") out.status = "active";
  }
  return out;
}

// Hide a metadata gid once its follow-up is in the list, and never let a
// finished metadata record stand as its own completed download. A metadata
// gid whose follow-up has not appeared yet stays, as "fetching", so the row
// does not flash through Done. `handoffs` is metadata gid → torrent gid, for
// the list to keep the same selection. `forget` is stopped metadata gids to
// `removeDownloadResult`, so a relaunch cannot restore them.
export function collapseMagnetDownloads(downloads) {
  const list = Array.isArray(downloads) ? downloads : [];
  const byGid = new Map(list.map((dl) => [dl.gid, dl]));
  const hidden = new Set();
  const parentByChild = new Map();

  for (const dl of list) {
    for (const child of followedByGids(dl)) {
      if (!byGid.has(child)) continue;
      hidden.add(dl.gid);
      parentByChild.set(child, dl);
    }
    const parentGid = followingGid(dl);
    const parent = parentGid ? byGid.get(parentGid) : null;
    if (parent && isMetadataParent(parent)) {
      hidden.add(parent.gid);
      parentByChild.set(dl.gid, parent);
    }
  }

  for (const dl of list) {
    if (hidden.has(dl.gid)) continue;
    if ((dl.status === "complete" || dl.status === "removed") && isMetadataParent(dl) && !followedByGids(dl).length) {
      hidden.add(dl.gid);
    }
  }

  const rows = [];
  const handoffs = [];
  const seenHandoff = new Set();
  for (const dl of list) {
    if (hidden.has(dl.gid)) continue;
    const parent = parentByChild.get(dl.gid) || null;
    if (parent && !seenHandoff.has(`${parent.gid}>${dl.gid}`)) {
      seenHandoff.add(`${parent.gid}>${dl.gid}`);
      handoffs.push({ from: parent.gid, to: dl.gid });
    }
    rows.push(presentMagnetRow(dl, parent));
  }

  const forget = [];
  for (const gid of hidden) {
    const dl = byGid.get(gid);
    if (!dl) continue;
    if (dl.status === "complete" || dl.status === "error" || dl.status === "removed") forget.push(gid);
  }
  return { rows, hidden: [...hidden], handoffs, forget };
}

// Finished rows from Garia's history that aria2 no longer knows, in front of
// aria2's own stopped rows: they finished earlier. A gid aria2 still has, live
// or stopped, is aria2's row and newer.
export function withHistory(stopped, live, history) {
  if (!Array.isArray(history) || !history.length) return stopped;
  const known = new Set([...live, ...stopped].map((dl) => dl.gid));
  const old = history.filter((dl) => dl?.gid && !known.has(dl.gid));
  return old.length ? [...old, ...stopped] : stopped;
}

export function quietCaptureDir({
  quietMode = false,
  quietCategoryId = "",
  categories = [],
  downloadDir = "",
  fallbackDir = "",
} = {}) {
  const fallback = String(fallbackDir || "").replace(/\/+$/, "");
  if (quietMode !== true) return fallback;
  const cat = findCategoryById(categories, quietCategoryId);
  if (!cat) return fallback;
  const base = String(downloadDir || "").replace(/\/+$/, "");
  const folder = String(cat.folder || cat.name || "").trim();
  if (!folder) return base || fallback;
  if (folder.startsWith("/")) return folder.replace(/\/+$/, "");
  return base ? `${base}/${folder}` : folder;
}

export function purgeFailures(gids, answers, removed, finalAttempt) {
  const left = [];
  let reason = "";
  gids.forEach((gid, i) => {
    const error = answers[i]?.error;
    if (!error) return;
    if (finalAttempt && removed.has(gid) && error === `GID ${gid} is not found`) return;
    left.push(gid);
    if (!reason) reason = error;
  });
  return { left, reason };
}
