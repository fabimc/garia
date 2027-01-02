import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import {
  bulkPriorityMap,
  desiredIndices,
  failureCategoryLabel,
  failureKind,
  indicesDiffer,
  isSlowDownload,
  isStalled,
  isTorrentDownload,
  leechersOf,
  parseChecksum,
  parseKilobytes,
  pickByRule,
  placeInQueue,
  prioritiesNeedAdvance,
  priorityDisplay,
  prioritySummary,
  recoveryNextStep,
  rowDownloadSpeed,
  sameOrder,
  scheduleHoldNote,
  seedUntilLabel,
  selectedIndicesOf,
  splitChecksum,
  torrentHealth,
  trackerRows,
  trackerStatus,
  connectionStateAfterPollError,
  formatEmptyQueueState,
  formatRecoverableNextStep,
  formatFfmpegMergeLine,
  renderShippedLicenses,
  formatCaptureFlowHint,
  formatMediaQualityLabel,
  formatTorrentStateMessage,
  formatDetailBadge,
  formatFilePriorityLabel,
  FILE_PRIORITY_TIERS,
  classifyIntakeUrl,
  reviewIntake,
  applyIntakePick,
  filterIntake,
  intakeReviewHint,
  formatIntakeMeta,
  contentKindFromUrl,
  mimeHintFromExt,
  captureTargetsFromPage,
  formatQueueScan,
  heldStatusLabel,
  splitNameForDisplay,
  housekeepingActions,
  formatRestartResumeNote,
  formatMediaOutputName,
  formatUnsupportedMerge,
  formatUnplayableMediaNote,
  formatPlaylistRuleNote,
  formatTorrentNextStep,
  formatTrackerSummary,
  newPackageId,
  packageDisplayName,
  packageSummary,
  groupDownloadsByPackage,
  packageActions,
  packageMenuExtras,
  formatWaitReason,
  siteRuleFor,
  applySiteRuleOptions,
  formatSiteRuleSummary,
  moveGidsToPackage,
  packageExportPayload,
  packageExportText,
  parseLinkListText,
  normalizeGrabJob,
  grabJobSummary,
  grabJobDue,
  normalizeTemplate,
  templateSummary,
  rememberedQualityRule,
  formatSetupCategoryHint,
  setupCategoriesPatch,
  normalizeTag,
  parseTagList,
  tagSummary,
  tagsOfGid,
  setTagsOnMap,
  filterGidsByTag,
  normalizeDestination,
  destinationSummary,
  applyDestinationChoice,
  containingFolderOf,
  organizeMenuExtras,
  queueGroupMeta,
  scheduledQueueRows,
  scheduleReviewSummary,
  schedulePersistHint,
  queueBulkExtras,
  torrentFileFilter,
  torrentBulkPriorityActions,
  normalizeBulkPriorityAction,
  formatTorrentHealthNote,
  qualityChoiceKind,
  formatQualityChoiceDetail,
  formatMediaRowExplain,
  collectEmbeddedMediaUrls,
  desktopHousekeepingItems,
  parseUrlSequence,
  expandUrlSequence,
  urlSequenceHint,
  parseClipboardExtensions,
  clipboardExtensionAllowed,
  filterClipboardUrls,
  parseMirrorUrls,
  quietCaptureSkipsConfirm,
  quietCaptureDir,
  notificationPermissionMessage,
  findCategoryById,
  formatSpeedLimitScope,
  diskConflictLabel,
  magnetDisplayName,
  announcesCompletion,
  collapseMagnetDownloads,
  withHistory,
  revealPath,
  purgeFailures,
} from "./parity.js";

test("clear confirmations name downloads and keep files on disk", async () => {
  const source = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  const openConfirm = source.slice(source.indexOf("  function openConfirm("), source.indexOf("  function closeConfirm()"));
  const clearActions = source.slice(source.indexOf("  async function clearFailed()"), source.indexOf("  async function stopSeedingAll()"));
  const element = () => ({
    textContent: "",
    checked: false,
    classList: { toggle(_name, hidden) { this.hidden = hidden; } },
  });
  const confirmTitle = element();
  const confirmName = element();
  const confirmKeepFiles = element();
  const confirmFileRow = element();
  const confirmTrash = element();
  const confirmTrashLabel = element();
  const confirmDelete = element();
  const snapshot = new Map();
  let opened = 0;
  const context = {
    snapshot, confirmTitle, confirmName, confirmKeepFiles, confirmFileRow,
    confirmTrash, confirmTrashLabel, confirmOverlay: {}, confirmCancel: {},
    closeConfirm() {}, openOverlay() { opened++; },
    document: { getElementById() { return confirmDelete; } },
    fileName: (dl) => dl.name,
    rowWroteBytes: () => true,
  };
  vm.createContext(context);
  vm.runInContext(`let confirmGids = []; let confirmKeepOnly = false;\n${openConfirm}\n${clearActions}`, context);

  await context.clearCompleted();
  assert.equal(opened, 0);
  snapshot.set("a", { gid: "a", status: "complete", name: "tiny-tray.bin" });
  await context.clearCompleted();
  assert.equal(confirmTitle.textContent, "Clear completed");
  assert.equal(confirmName.textContent, "tiny-tray.bin");
  assert.equal(confirmKeepFiles.textContent, "The file stays on disk.");
  assert.equal(confirmKeepFiles.classList.hidden, false);
  assert.equal(confirmFileRow.classList.hidden, true);
  assert.equal(confirmDelete.textContent, "Remove");

  snapshot.set("b", { gid: "b", status: "complete", name: "second.bin" });
  await context.clearCompleted();
  assert.equal(confirmName.textContent, "2 downloads");
  assert.equal(confirmKeepFiles.textContent, "The files stay on disk.");

  snapshot.set("c", { gid: "c", status: "error", name: "failed.bin" });
  await context.clearFailed();
  assert.equal(confirmTitle.textContent, "Clear failed");
  assert.equal(confirmName.textContent, "failed.bin");
  assert.equal(confirmKeepFiles.textContent, "The file stays on disk.");
  snapshot.set("d", { gid: "d", status: "error", name: "failed-again.bin" });
  await context.clearFailed();
  assert.equal(confirmName.textContent, "2 downloads");
  assert.equal(confirmKeepFiles.textContent, "The files stay on disk.");

  context.openConfirm(["a"]);
  assert.equal(confirmName.textContent, "tiny-tray.bin");
  assert.equal(confirmKeepFiles.classList.hidden, true);
  assert.equal(confirmFileRow.classList.hidden, false);
  assert.equal(confirmDelete.textContent, "Delete");
});

test("purge accepts a missing result only after successful removal and retries", () => {
  const missing = { error: "GID queued is not found" };
  const removed = new Set(["queued"]);
  assert.deepEqual(purgeFailures(["queued"], [missing], removed, false), {
    left: ["queued"], reason: missing.error,
  });
  assert.deepEqual(purgeFailures(["queued"], [missing], removed, true), {
    left: [], reason: "",
  });
  assert.deepEqual(purgeFailures(["queued"], [missing], new Set(), true), {
    left: ["queued"], reason: missing.error,
  });
  assert.deepEqual(purgeFailures(["queued"], [{ error: "GID other is not found" }], removed, true), {
    left: ["queued"], reason: "GID other is not found",
  });
  assert.deepEqual(purgeFailures(["queued"], [{ error: "Permission denied" }], removed, true), {
    left: ["queued"], reason: "Permission denied",
  });
});

test("purge reports only genuine remaining errors in mixed batches", () => {
  assert.deepEqual(purgeFailures(
    ["queued", "stuck", "done"],
    [{ error: "GID queued is not found" }, { error: "Still active" }, { result: "OK" }],
    new Set(["queued", "stuck"]),
    true,
  ), { left: ["stuck"], reason: "Still active" });
});

test("Linux disk-image extensions are labelled as such and archive hints stay readable", () => {
  assert.equal(classifyIntakeUrl("https://ex.test/app.iso", true).label, "Disk image");
  assert.equal(classifyIntakeUrl("https://ex.test/app.img", true).contentLabel, "Disk image");
  assert.equal(contentKindFromUrl("https://cdn.test/iso.app"), "other");
  assert.equal(mimeHintFromExt("iso"), "application/x-iso9660-image");
  const rows = [
    { file: true, content: "archive", queued: false },
    { file: true, content: "video", queued: false },
    { file: true, content: "disk", queued: false },
  ];
  assert.match(intakeReviewHint(rows), /In this batch: 1 archive, 1 video, 1 disk image\./);
});

test("a torrent is recognised by its metainfo or its info hash", () => {
  assert.equal(isTorrentDownload({ bittorrent: { info: { name: "a" } } }), true);
  assert.equal(isTorrentDownload({ infoHash: "abc" }), true);
  assert.equal(isTorrentDownload({ gid: "1" }), false);
  assert.equal(isTorrentDownload(null), false);
});

test("row download speed is shown only while active", () => {
  const dl = { status: "active", downloadSpeed: "1677721" };
  assert.equal(rowDownloadSpeed(dl), 1677721);
  for (const status of ["paused", "waiting", "complete", "error", "removed", "merging", "seeding"]) {
    assert.equal(rowDownloadSpeed({ ...dl, status }), 0, status);
  }
  assert.equal(rowDownloadSpeed(null), 0);
});

test("high files are requested before normal and low", () => {
  const files = [
    { index: 1, length: 10, completedLength: 0, priority: "high" },
    { index: 2, length: 10, completedLength: 0, priority: "normal" },
    { index: 3, length: 10, completedLength: 0, priority: "low" },
    { index: 4, length: 10, completedLength: 0, priority: "off" },
  ];
  assert.deepEqual(desiredIndices(files), [1]);
  files[0].completedLength = 10;
  // A finished high file stays selected so aria2 does not drop it.
  assert.deepEqual(desiredIndices(files), [1, 2]);
  files[1].completedLength = 10;
  assert.deepEqual(desiredIndices(files), [1, 2, 3]);
});

test("an unfinished high file keeps the later tiers waiting", () => {
  const files = [
    { index: 1, length: 10, completedLength: 4, priority: "high" },
    { index: 2, length: 10, completedLength: 0, priority: "normal" },
  ];
  assert.deepEqual(desiredIndices(files), [1]);
  assert.equal(prioritiesNeedAdvance(files), true);
  assert.equal(prioritiesNeedAdvance([{ priority: "normal" }]), false);
});

test("a file with no size yet is not treated as finished", () => {
  const files = [
    { index: 1, length: 0, completedLength: 0, priority: "high" },
    { index: 2, length: 10, completedLength: 0, priority: "normal" },
  ];
  assert.deepEqual(desiredIndices(files), [1]);
});

test("selected indices ignore files aria2 has skipped", () => {
  const files = [
    { index: 2, selected: "true" },
    { index: 1, selected: "false" },
    { index: 3, selected: true },
    { index: 4, selected: false },
  ];
  assert.deepEqual(selectedIndicesOf(files), [2, 3]);
  assert.equal(indicesDiffer([2, 3], [2, 3]), false);
  assert.equal(indicesDiffer([1], [2, 3]), true);
  assert.equal(prioritiesNeedAdvance([{ priority: "normal" }]), false);
  assert.equal(prioritiesNeedAdvance([{ priority: false }]), false);
});

test("health is judged from the peers aria2 has actually reached", () => {
  assert.equal(torrentHealth({ seeders: 6, peers: 6 }).label, "Healthy");
  assert.equal(torrentHealth({ seeders: 2, peers: 4 }).label, "Healthy");
  assert.equal(torrentHealth({ seeders: 1, peers: 1 }).label, "OK");
  assert.equal(torrentHealth({ seeders: 0, peers: 3, leechers: 3 }).label, "Weak");
  assert.equal(torrentHealth().label, "No peers");
  assert.match(torrentHealth({ seeders: 1, leechers: 2, peers: 3 }).title, /1 seeds/);
});

test("leechers come from the peer list, or from connections minus seeds", () => {
  assert.equal(leechersOf({
    peers: [{ seeder: "true" }, { seeder: "false" }, { seeder: "false" }],
  }), 2);
  assert.equal(leechersOf({ connections: 5, seeders: 2 }), 3);
  assert.equal(leechersOf({ connections: 1, seeders: 4 }), 0);
});

test("stalled is a torrent with somewhere left to go and nobody on it", () => {
  const base = {
    bittorrent: {},
    status: "active",
    totalLength: "100",
    completedLength: "10",
    downloadSpeed: "0",
    connections: "0",
  };
  assert.equal(isStalled(base), true);
  assert.equal(isStalled({ ...base, downloadSpeed: "1" }), false);
  assert.equal(isStalled({ ...base, connections: "2" }), false);
  assert.equal(isStalled({ ...base, totalLength: "0" }), false);
  assert.equal(isStalled({ ...base, seeder: "true" }), false);
  assert.equal(isStalled({ ...base, status: "paused" }), false);
  assert.equal(isStalled({ gid: "1", status: "active", totalLength: "100", completedLength: "1" }), false);
});

test("seed until names the rule that will stop a torrent", () => {
  assert.equal(seedUntilLabel(1.5, 0), "Seed until ratio 1.5×");
  assert.equal(seedUntilLabel(0, 30), "Seed until 30 min");
  assert.equal(seedUntilLabel(2, 90), "Seed until ratio 2× or 90 min");
  assert.equal(seedUntilLabel(0, 0), "Seed until you stop it");
});

test("move to top and move to end keep the relative order of the selection", () => {
  const order = ["a", "b", "c", "d"];
  assert.deepEqual(placeInQueue(order, ["c", "a"], "top"), ["a", "c", "b", "d"]);
  assert.deepEqual(placeInQueue(order, ["b"], "end"), ["a", "c", "d", "b"]);
  assert.equal(sameOrder(order, placeInQueue(order, ["a"], "top")), true);
  assert.equal(sameOrder(order, placeInQueue(order, ["d"], "end")), true);
  assert.deepEqual(placeInQueue(order, [], "top"), order);
});

test("tracker rows flatten announce tiers and status follows connected peers", () => {
  assert.deepEqual(trackerRows([["http://a"], ["udp://b", "http://c"]]), [
    { tier: 1, url: "http://a" },
    { tier: 2, url: "udp://b" },
    { tier: 2, url: "http://c" },
  ]);
  assert.deepEqual(trackerRows(null), []);
  assert.equal(trackerStatus(0), "Waiting");
  assert.equal(trackerStatus(3), "Working");
});

test("a custom cap is kilobytes per second, and a blank field clears it", () => {
  assert.equal(parseKilobytes(""), 0);
  assert.equal(parseKilobytes("  1.5 "), 1536);
  assert.equal(parseKilobytes("0"), 0);
  assert.equal(parseKilobytes("-1"), null);
  assert.equal(parseKilobytes("fast"), null);
});

test("schedule hold notes name the reason a row is waiting", () => {
  assert.equal(scheduleHoldNote({ held: false }), "");
  assert.equal(scheduleHoldNote({ held: true, startAtLabel: "3:00 PM" }), "starts 3:00 PM");
  assert.equal(scheduleHoldNote({ held: true, queueStopped: true }), "Queue stopped");
  assert.equal(
    scheduleHoldNote({ held: true, scheduleBlocked: true, scheduleStartLabel: "2:00 AM" }),
    "starts 2:00 AM",
  );
});

test("failure kinds group aria2 and merge errors for the UI", () => {
  assert.equal(failureKind({ errorCode: 32 }), "checksum");
  assert.equal(failureKind({ errorCode: 24 }), "auth");
  assert.equal(failureKind({ errorCode: 6 }), "network");
  assert.equal(failureKind({ jobError: "ffmpeg missing" }), "media");
  assert.equal(failureCategoryLabel("checksum"), "Checksum");
  assert.equal(failureCategoryLabel(""), "");
});

test("checksum parsing matches aria2's accepted forms", () => {
  const parsed = parseChecksum("sha256=abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789");
  assert.equal(parsed.spec, "sha-256=abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789");
  assert.deepEqual(splitChecksum(parsed.spec)?.algo, "sha-256");
  assert.ok(parseChecksum("not-a-hash")?.error);
});

test("playlist rules pick the tallest quality inside the cap", () => {
  const choices = [
    { label: "1080p" },
    { label: "720p" },
    { label: "Audio" },
  ];
  assert.equal(pickByRule(choices, "best").label, "1080p");
  assert.equal(pickByRule(choices, "720").label, "720p");
  assert.equal(pickByRule(choices, "480").label, "720p");
  assert.equal(pickByRule(choices, "audio").label, "Audio");
});

test("priority labels match the detail panel wording", () => {
  assert.equal(priorityDisplay("high"), "High");
  assert.equal(priorityDisplay("off"), "Off");
  assert.equal(priorityDisplay(false), "Normal");
});

test("empty queue copy follows filter and connection state", () => {
  const fresh = formatEmptyQueueState({ modNHint: "Ctrl+N" });
  assert.equal(fresh.title, "No downloads yet");
  assert.match(fresh.sub, /Ctrl\+N/);
  assert.equal(fresh.action?.id, "new-download");
  assert.equal(formatEmptyQueueState({ filter: "torrents", hasAnyDownloads: true }).title, "No torrents");
  assert.equal(
    formatEmptyQueueState({ filter: "waiting", hasAnyDownloads: true, queueStopped: true }).action?.id,
    "start-queue",
  );
  assert.equal(
    formatEmptyQueueState({ filter: "waiting", hasAnyDownloads: true, queueStopped: false }).action?.id,
    "new-download",
  );
  assert.equal(
    formatEmptyQueueState({ filter: "active", hasAnyDownloads: true, hasSearch: true }).action?.id,
    "clear-search",
  );
  assert.equal(
    formatEmptyQueueState({ filter: "paused", hasAnyDownloads: true, hasSearch: false }).action?.id,
    "view-all",
  );
  assert.equal(
    formatEmptyQueueState({ filter: "seeding", hasAnyDownloads: true, hasSearch: false }).action?.id,
    "view-all",
  );
  assert.equal(formatEmptyQueueState({ connError: true }).title, "Can't reach aria2");
});

test("initial poll failures wait only during the engine startup grace period", () => {
  assert.equal(connectionStateAfterPollError(true, 5_000, 4_999), "waiting");
  assert.equal(connectionStateAfterPollError(true, 5_000, 5_000), "error");
  assert.equal(connectionStateAfterPollError(false, 5_000, 4_999), "error");
});

test("recoverable failures name a next step", () => {
  assert.match(formatRecoverableNextStep(24), /Settings/i);
  assert.match(formatRecoverableNextStep(32), /checksum/i);
  assert.match(formatRecoverableNextStep(0), /Retry/i);
});

test("ffmpeg merge line reflects bundled vs missing", () => {
  assert.match(formatFfmpegMergeLine({ hasFfmpeg: false }), /missing/i);
  assert.match(formatFfmpegMergeLine({ hasFfmpeg: true, ffmpegSource: "bundled" }), /ships/i);
  assert.match(formatFfmpegMergeLine({ hasFfmpeg: true, ffmpegSource: "system" }), /your own/i);
});

test("a tool left to the system loses the license of the shipped copy", () => {
  const lines = { ffmpeg: { textContent: "LGPL-2.1." }, "yt-dlp": { textContent: "Unlicense." } };
  const root = { querySelector: (q) => lines[q.match(/"(.+)"/)[1]] ?? null };
  renderShippedLicenses([
    { id: "aria2", shipped: false },
    { id: "ffmpeg", shipped: false },
    { id: "yt-dlp", shipped: true },
  ], root);
  assert.match(lines.ffmpeg.textContent, /your system/);
  assert.equal(lines["yt-dlp"].textContent, "Unlicense.");
});

test("capture hints name the source", () => {
  assert.match(formatCaptureFlowHint("clipboard"), /copied/i);
  assert.match(formatCaptureFlowHint("extension"), /browser/i);
});

test("media quality labels combine resolution and format", () => {
  assert.equal(formatMediaQualityLabel({ height: 1080, ext: "mp4" }), "1080p · mp4");
});

test("torrent state messages cover stall and queue", () => {
  const stalled = {
    bittorrent: {},
    status: "active",
    totalLength: "100",
    completedLength: "10",
    downloadSpeed: "0",
    connections: "0",
  };
  assert.match(formatTorrentStateMessage(stalled), /Stalled/i);
  assert.match(formatTorrentStateMessage({ status: "waiting" }), /Queued/i);
});

test("detail badges distinguish torrent, video, and http", () => {
  assert.equal(formatDetailBadge({ bittorrent: {} }), "Torrent");
  assert.equal(formatDetailBadge({ job: {} }), "Video");
  assert.equal(formatDetailBadge({ gid: "1" }), "HTTP");
});

test("file priority labels match the tier names in the UI", () => {
  assert.equal(formatFilePriorityLabel("high"), "High");
  assert.equal(formatFilePriorityLabel(false), "Normal");
  assert.deepEqual(FILE_PRIORITY_TIERS.map(formatFilePriorityLabel), ["High", "Normal", "Low", "Off"]);
});

test("bulk intake selects files and leaves pages off", () => {
  const isFile = (url) => /\.(zip|iso)(\?|$)/i.test(url);
  const rows = reviewIntake([
    "https://ex.test/a.zip",
    "https://ex.test/read",
    "magnet:?xt=urn:btih:abc",
    "https://ex.test/a.zip",
    "ftp://files.test/pub/",
    "ftp://files.test/disk.iso",
  ], { isDirectFile: isFile });
  assert.deepEqual(rows.map((row) => [row.kind, row.selected]), [
    ["file", true],
    ["page", false],
    ["magnet", true],
    ["ftp", false],
    ["ftp-file", true],
  ]);
  assert.equal(classifyIntakeUrl("https://ex.test/a.zip", isFile).label, "Archive");
  assert.equal(classifyIntakeUrl("https://ex.test/a.zip", isFile).content, "archive");
  assert.equal(classifyIntakeUrl("https://ex.test/a.zip", isFile).mime, "application/zip");
  assert.match(intakeReviewHint(rows), /3 files start selected/);
  assert.match(intakeReviewHint(rows), /2 other links stay off/);
  assert.match(intakeReviewHint(rows), /1 archive/);
  assert.match(intakeReviewHint(rows), /1 disk image/);
  assert.match(
    intakeReviewHint([{ file: true, queued: false }, { file: false, queued: false }]),
    /1 file starts selected\. 1 other link stays off/,
  );
});

test("intake content kinds and filters name video, archive, and disk links", () => {
  assert.equal(contentKindFromUrl("https://cdn.test/clip.mp4"), "video");
  assert.equal(contentKindFromUrl("https://cdn.test/pack.zip"), "archive");
  assert.equal(contentKindFromUrl("https://cdn.test/os.iso"), "disk");
  assert.equal(mimeHintFromExt("mp4"), "video/mp4");
  const isFile = (url) => /\.(mp4|zip|pdf|iso|img)(\?|$)/i.test(url);
  const rows = reviewIntake([
    "https://cdn.test/clip.mp4",
    "https://cdn.test/pack.zip",
    "https://cdn.test/os.iso",
    "https://cdn.test/notes.pdf",
    "https://cdn.test/about",
  ], { isDirectFile: isFile });
  assert.deepEqual(rows.map((row) => row.content), ["video", "archive", "disk", "document", "page"]);
  assert.deepEqual(applyIntakePick(rows, "video").map((row) => row.selected), [true, false, false, false, false]);
  assert.deepEqual(applyIntakePick(rows, "archive").map((row) => row.selected), [false, true, false, false, false]);
  assert.deepEqual(applyIntakePick(rows, "disk").map((row) => row.selected), [false, false, true, false, false]);
  assert.equal(filterIntake(rows, { content: "video" }).length, 1);
  assert.equal(filterIntake(rows, { content: "disk" }).length, 1);
  assert.equal(filterIntake(rows, { host: "cdn.test", fileOnly: true }).length, 4);
  assert.equal(formatIntakeMeta(rows[0]).mime, "video/mp4");
  assert.equal(formatIntakeMeta(rows[0]).contentLabel, "Video");
  assert.equal(formatIntakeMeta(rows[2]).contentLabel, "Disk image");
});

test("a link already in the list stays unticked, including All and Files", () => {
  const rows = reviewIntake(
    ["https://ex.test/a.zip", "https://ex.test/b.zip"],
    { isDirectFile: () => true, alreadyHave: (url) => url.endsWith("a.zip") },
  );
  assert.equal(rows[0].selected, false);
  assert.equal(rows[0].queued, true);
  assert.deepEqual(applyIntakePick(rows, "all").map((row) => row.selected), [false, true]);
  assert.deepEqual(applyIntakePick(rows, "files").map((row) => row.selected), [false, true]);
  assert.deepEqual(applyIntakePick(rows, "none").map((row) => row.selected), [false, false]);
  assert.match(intakeReviewHint(rows), /already in the list/);
});

test("packages group related downloads and offer scoped actions", () => {
  const id = newPackageId(1);
  assert.match(id, /^pkg-/);
  assert.equal(packageDisplayName({ host: "www.cdn.test", count: 4 }), "cdn.test (4)");
  assert.equal(packageDisplayName({ count: 3 }), "Batch of 3");
  const downloads = [
    { gid: "a", status: "active" },
    { gid: "b", status: "error" },
    { gid: "c", status: "complete" },
    { gid: "d", status: "waiting" },
  ];
  const map = {
    a: { id: "p1", name: "cdn.test (3)" },
    b: { id: "p1", name: "cdn.test (3)" },
    c: { id: "p1", name: "cdn.test (3)" },
  };
  const grouped = groupDownloadsByPackage(downloads, (gid) => map[gid]);
  assert.equal(grouped.packages.length, 1);
  assert.equal(grouped.packages[0].items.length, 3);
  assert.equal(grouped.ungrouped.length, 1);
  assert.deepEqual(packageSummary(grouped.packages[0].items), {
    total: 3, active: 1, waiting: 0, paused: 0, error: 1, complete: 1, seeding: 0, merging: 0,
  });
  assert.deepEqual(
    packageActions({
      samePackage: true,
      failed: 1,
      active: 1,
      waiting: 0,
      paused: 0,
      completed: 1,
      packageSize: 3,
      selected: 1,
    }).map((item) => item.action),
    ["select-package", "pause-package", "retry-package", "clear-package-completed"],
  );
  assert.deepEqual(packageActions({ samePackage: false, failed: 2 }), []);
});

test("wait reasons distinguish queue, schedule, and failure", () => {
  assert.match(formatWaitReason({ status: "waiting", queueStopped: true }), /Queue is stopped/);
  assert.match(formatWaitReason({ status: "waiting" }), /free slot/);
  assert.equal(formatWaitReason({ held: true, holdNote: "starts Fri 9:00" }), "starts Fri 9:00");
  assert.match(formatWaitReason({ status: "error", errorCode: 24 }), /Login/);
  assert.match(formatWaitReason({ status: "error", errorCode: 5 }), /speed|cap|traffic/i);
});

test("site rules match host and merge options onto an add", () => {
  const rules = [
    { host: "cdn.example", referrer: "https://cdn.example/", extraHeaders: ["X-Token: a"], alwaysQueue: true },
    { host: "files.example.com", defaultDir: "/Downloads/Files", qualityRule: "1080" },
  ];
  assert.equal(siteRuleFor("https://cdn.example/a.zip", rules).host, "cdn.example");
  assert.equal(siteRuleFor("https://mirror.cdn.example/a.zip", rules).host, "cdn.example");
  assert.equal(siteRuleFor("https://other.test/a.zip", rules), null);
  const options = applySiteRuleOptions({ dir: "/tmp" }, rules[0]);
  assert.equal(options.dir, "/tmp");
  assert.equal(options.referer, "https://cdn.example/");
  assert.equal(options.pause, "true");
  assert.deepEqual(options.header, ["X-Token: a"]);
  assert.match(formatSiteRuleSummary(rules[1]), /folder/);
  assert.match(formatSiteRuleSummary(rules[1]), /1080/);
});

test("packages can move, export, and become templates", () => {
  const start = [
    { id: "p1", name: "One", gids: ["a", "b"], createdAt: 1 },
    { id: "p2", name: "Two", gids: ["c"], createdAt: 2 },
  ];
  const moved = moveGidsToPackage(start, ["a", "c"], "p2");
  assert.deepEqual(moved.find((p) => p.id === "p1").gids, ["b"]);
  assert.deepEqual(moved.find((p) => p.id === "p2").gids.sort(), ["a", "c"]);
  assert.deepEqual(moveGidsToPackage(moved, ["a"], null).find((p) => p.id === "p2").gids, ["c"]);
  const payload = packageExportPayload({
    name: "Dump",
    urls: ["https://a.test/x.zip", { url: "https://a.test/y.mp4", out: "clip.mp4" }],
  });
  assert.equal(payload.version, 1);
  assert.equal(payload.urls[1].out, "clip.mp4");
  assert.equal(packageExportText(payload), "https://a.test/x.zip\nhttps://a.test/y.mp4");
  assert.deepEqual(
    parseLinkListText("# note\nhttps://a.test/x.zip\nhttps://a.test/x.zip\nnot-a-url"),
    ["https://a.test/x.zip"],
  );
  assert.equal(templateSummary(normalizeTemplate(payload)), "2 saved links");
  assert.deepEqual(
    packageMenuExtras({ samePackage: true, hasPackages: true, selected: 2 }).map((i) => i.action),
    ["move-package", "ungroup-package", "copy-package-urls", "save-package-template"],
  );
});

test("grab jobs fire once per day or week after their minute", () => {
  const job = normalizeGrabJob({
    name: "Nightly",
    urls: ["https://a.test/a.zip"],
    every: "daily",
    atMinute: 2 * 60,
    lastRunAt: 0,
  });
  assert.match(grabJobSummary(job), /1 link/);
  assert.match(grabJobSummary(job), /daily/);
  const morning = new Date("2026-10-28T01:00:00");
  const evening = new Date("2026-10-28T03:00:00");
  assert.equal(grabJobDue(job, { now: morning }), false);
  assert.equal(grabJobDue(job, { now: evening }), true);
  assert.equal(grabJobDue(job, { now: evening, lastRunAt: evening.getTime() }), false);
  const weekly = normalizeGrabJob({ ...job, every: "weekly", weekday: 3 }); // Wed
  assert.equal(grabJobDue(weekly, { now: evening }), true); // 2026-10-28 is Wed
  assert.equal(grabJobDue(weekly, { now: new Date("2026-10-29T03:00:00") }), false);
  assert.equal(rememberedQualityRule("720"), "720");
  assert.equal(rememberedQualityRule(""), "best");
  assert.equal(rememberedQualityRule("nope"), "best");
});

test("the extension collector matches the shared page-capture helper", () => {
  const source = readFileSync(new URL("../extensions/garia/file-types.js", import.meta.url), "utf8");
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox);
  const sample = {
    pageUrl: "https://ex.test/watch#part",
    links: ["https://ex.test/watch", "https://ex.test/next", "blob:https://ex.test/x"],
    media: ["https://cdn.test/clip.mp4", "https://ex.test/next"],
  };
  assert.equal(
    JSON.stringify(sandbox.gariaCaptureTargets(sample)),
    JSON.stringify(captureTargetsFromPage(sample)),
  );
});

test("extension handoffs stay open for download, message, and batch captures", async () => {
  const opened = [];
  const cancelled = [];
  const timers = [];
  const listeners = {};
  const event = (name) => ({ addListener: (fn) => { listeners[name] = fn; } });
  const sandbox = {
    URLSearchParams,
    setTimeout: (...args) => timers.push(args),
    gariaIsHttpUrl: (url) => /^https?:/.test(url),
    gariaIsFileUrl: (url) => url.endsWith(".zip"),
    gariaBasename: (name) => name.split("/").pop(),
    gariaBasenameFromUrl: (url) => url.split("/").pop(),
    chrome: {
      runtime: { onInstalled: event("installed"), onMessage: event("message"), getURL: (path) => `extension://${path}` },
      contextMenus: { removeAll: () => Promise.resolve(), create: () => {}, onClicked: event("menu") },
      action: { onClicked: event("action") },
      downloads: { onCreated: event("download"), cancel: async (id) => cancelled.push(id) },
      tabs: { create: (tab) => { opened.push(tab); return Promise.resolve({ id: opened.length }); } },
    },
  };
  vm.createContext(sandbox);
  vm.runInContext(readFileSync(new URL("../extensions/garia/background.js", import.meta.url), "utf8"), sandbox);

  listeners.download({ id: 7, url: "https://example.test/file.zip", filename: "/tmp/file.zip" });
  await new Promise(setImmediate);
  assert.deepEqual(cancelled, [7]);
  assert.equal(opened[0].active, true);
  let url = new URL(opened[0].url);
  assert.equal(url.searchParams.get("url"), "https://example.test/file.zip");
  assert.equal(url.searchParams.get("name"), "file.zip");
  assert.equal(url.searchParams.get("confirm"), "1");

  listeners.message({ type: "capture", url: "https://example.test/other.zip" });
  listeners.menu({ menuItemId: "garia-selection", selectionText: "https://example.test/a.zip https://example.test/b.zip" }, {});
  const longUrls = Array.from({ length: 200 }, (_, i) => `https://example.test/${i}-${"x".repeat(30)}.zip`);
  listeners.menu({ menuItemId: "garia-selection", selectionText: longUrls.join(" ") }, {});
  assert.equal(opened.length, 4);
  assert.ok(opened.every((tab) => tab.active));
  assert.equal(new URL(opened[2].url).searchParams.get("urls"), "https://example.test/a.zip\nhttps://example.test/b.zip");
  url = new URL(opened[3].url);
  assert.equal(url.searchParams.get("batch"), "1");
  assert.equal(decodeURIComponent(url.hash.slice(1)), longUrls.join("\n"));
  assert.deepEqual(timers, []);
});

test("extension handoff can retry a dismissed prompt, including long batches", async () => {
  const source = readFileSync(new URL("../extensions/garia/handoff.js", import.meta.url), "utf8");
  for (const packed of ["", "https://example.test/a.zip\nhttps://example.test/b.zip"]) {
    const clipboard = [];
    const retry = { hidden: true, addEventListener: (_event, fn) => { retry.click = fn; } };
    const location = {
      search: packed ? "?batch=1&from=extension" : "?url=https%3A%2F%2Fexample.test%2Fa.zip&confirm=1",
      hash: packed ? `#${encodeURIComponent(packed)}` : "",
      href: "",
    };
    const sandbox = {
      URLSearchParams, location,
      document: { getElementById: () => retry },
      navigator: { clipboard: { writeText: async (value) => clipboard.push(value) } },
    };
    vm.runInNewContext(source, sandbox);
    await new Promise(setImmediate);
    assert.equal(retry.hidden, false);
    const first = location.href;
    assert.ok(first.startsWith("garia://add?"));
    location.href = "";
    await retry.click();
    assert.equal(location.href, first);
    assert.deepEqual(clipboard, packed ? [packed, packed] : []);
  }
});

test("extension handoff without a payload stays put and hides retry", () => {
  const source = readFileSync(new URL("../extensions/garia/handoff.js", import.meta.url), "utf8");
  const retry = { hidden: true, addEventListener: () => assert.fail("retry wired without a payload") };
  const location = { search: "", hash: "", href: "" };
  vm.runInNewContext(source, {
    URLSearchParams, location,
    document: { getElementById: () => retry },
    navigator: { clipboard: { writeText: async () => assert.fail("clipboard written") } },
  });
  assert.equal(retry.hidden, true);
  assert.equal(location.href, "");
});

test("extension leaves Alt- and Ctrl-clicked file links to the browser", () => {
  const source = readFileSync(new URL("../extensions/garia/content.js", import.meta.url), "utf8");
  const handlers = {};
  const messages = [];
  const sandbox = {
    URL,
    location: { href: "https://example.test/" },
    document: { baseURI: "https://example.test/", addEventListener: (type, fn) => { handlers[type] = fn; } },
    window: {},
    chrome: { runtime: { sendMessage: (message) => { messages.push(message); return Promise.resolve(); } } },
    gariaIsFileUrl: (url) => url.endsWith(".zip"),
    gariaBasenameFromUrl: () => "file.zip",
  };
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox);
  let prevented = false;
  const event = {
    isTrusted: true,
    button: 0, altKey: true, ctrlKey: false, shiftKey: false,
    target: { closest: () => ({ href: "https://example.test/file.zip", getAttribute: () => "" }) },
    preventDefault: () => { prevented = true; },
    stopPropagation() {},
  };
  handlers.mousedown(event);
  handlers.click(event);
  assert.equal(prevented, false);
  assert.deepEqual(messages.map((m) => [m.type, m.url]), [
    ["bypass-download", "https://example.test/file.zip"],
    ["bypass-download", "https://example.test/file.zip"],
  ]);
  messages.length = 0;
  event.altKey = false;
  event.ctrlKey = true;
  handlers.click(event);
  assert.equal(prevented, false);
  assert.equal(messages[0].type, "bypass-download");
  messages.length = 0;
  event.ctrlKey = false;
  handlers.mousedown(event);
  assert.equal(messages.length, 0);
  handlers.click(event);
  assert.equal(prevented, true);
  assert.equal(messages[0].type, "capture");
  assert.equal(messages[0].url, "https://example.test/file.zip");

  // A page clicking its own link is not a person clicking it.
  messages.length = 0;
  prevented = false;
  event.isTrusted = false;
  handlers.click(event);
  event.altKey = true;
  handlers.mousedown(event);
  handlers.click(event);
  assert.equal(prevented, false);
  assert.equal(messages.length, 0);
});

test("a link bypass skips download takeover once, including redirects", async () => {
  const source = readFileSync(new URL("../extensions/garia/background.js", import.meta.url), "utf8");
  const listeners = {};
  const cancelled = [];
  const event = (name) => ({ addListener: (fn) => { listeners[name] = fn; } });
  let now = 1000;
  const sandbox = {
    URLSearchParams, Date: { now: () => now },
    gariaIsHttpUrl: (url) => /^https?:/.test(url),
    gariaIsFileUrl: (url) => url.endsWith(".zip"),
    gariaBasename: () => "file.zip",
    gariaBasenameFromUrl: () => "file.zip",
    chrome: {
      runtime: { onInstalled: event("installed"), onMessage: event("message"), getURL: (path) => path },
      contextMenus: { removeAll() {}, create() {}, onClicked: event("menu") },
      action: { onClicked: event("action") },
      tabs: { create: () => Promise.resolve({ id: 1 }) },
      downloads: { onCreated: event("download"), cancel: async (id) => { cancelled.push(id); } },
    },
  };
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox);
  const url = "https://example.test/file.zip";
  listeners.message({ type: "bypass-download", url });
  // A download takeover would ignore anyway must not spend the bypass.
  listeners.download({ id: 1, url, byExtensionId: "other" });
  listeners.download({ id: 2, url, finalUrl: "https://cdn.test/file.zip" });
  listeners.download({ id: 3, url, finalUrl: "https://cdn.test/file.zip" });
  now += 3000;
  listeners.message({ type: "bypass-download", url: "https://cdn.test/file.zip" });
  listeners.download({ id: 4, url: "https://mirror.test/file.zip", finalUrl: "https://cdn.test/file.zip" });
  listeners.message({ type: "bypass-download", url });
  now += 10001;
  listeners.download({ id: 5, url });
  await new Promise(setImmediate);
  assert.deepEqual(cancelled, [3, 5]);
});

test("page capture lists embedded media before links and drops the page itself", () => {
  const urls = captureTargetsFromPage({
    pageUrl: "https://ex.test/watch",
    links: [
      "https://ex.test/watch",
      "https://ex.test/watch#top",
      "https://ex.test/next",
      "blob:https://ex.test/clip",
      "magnet:?xt=urn:btih:abc",
    ],
    media: ["https://cdn.test/clip.mp4", "https://ex.test/next"],
  });
  assert.deepEqual(urls, [
    "https://cdn.test/clip.mp4",
    "https://ex.test/next",
    "magnet:?xt=urn:btih:abc",
  ]);
});

test("queue scan words only surface row modifiers", () => {
  assert.deepEqual(formatQueueScan("active"), { key: "", label: "" });
  assert.equal(formatQueueScan("waiting").label, "");
  assert.equal(formatQueueScan("complete").label, "");
  assert.equal(formatQueueScan("error").label, "");
  assert.equal(formatQueueScan("active", { stalled: true }).label, "");
  assert.equal(formatQueueScan("active", { slow: true }).label, "");
  // Scheduled / Merging live in the status cell — never also as a scan chip.
  assert.equal(formatQueueScan("active", { scheduled: true }).label, "");
  assert.equal(formatQueueScan("merging").label, "");
  assert.equal(formatQueueScan("paused", { queueStopped: true }).label, "Stopped");
  assert.equal(formatQueueScan("waiting", { queueStopped: true }).label, "Stopped");
  assert.equal(formatQueueScan("paused", { scheduleHeld: true }).label, "Held");
  assert.equal(formatQueueScan("paused").label, "");
  // Stop Queue still surfaces as a modifier even when a start time is set;
  // the status line already says Scheduled.
  assert.equal(
    formatQueueScan("paused", { scheduled: true, queueStopped: true }).label,
    "Stopped",
  );
});

test("held status line does not compete with Stopped/Held chips", () => {
  assert.equal(
    heldStatusLabel({ held: true, startHeld: true }),
    "Scheduled",
  );
  assert.equal(
    heldStatusLabel({ held: true, queueStopped: true }),
    "Paused",
  );
  assert.equal(
    heldStatusLabel({ held: true, scheduleWindowHeld: true, showBar: true, pct: 42 }),
    "42% · Paused",
  );
  assert.equal(heldStatusLabel({ held: false }), "");
});

test("splitNameForDisplay keeps extension in a non-shrinking tail", () => {
  const short = splitNameForDisplay("readme.txt");
  assert.equal(short.head, "readme.txt");
  assert.equal(short.tail, "");
  const long = splitNameForDisplay("Ubuntu.24.04.Desktop.amd64.iso");
  assert.ok(long.tail.endsWith(".iso"));
  assert.ok(long.head.length > 0);
  assert.equal(long.head + long.tail, "Ubuntu.24.04.Desktop.amd64.iso");
});

test("uGet-style URL sequences expand with padding", () => {
  assert.equal(parseUrlSequence("https://cdn.example/a.zip"), null);
  assert.deepEqual(
    expandUrlSequence("https://cdn.example/file[01-03].zip"),
    [
      "https://cdn.example/file01.zip",
      "https://cdn.example/file02.zip",
      "https://cdn.example/file03.zip",
    ],
  );
  assert.deepEqual(
    expandUrlSequence("https://cdn.example/v[1:3].mp4"),
    [
      "https://cdn.example/v1.mp4",
      "https://cdn.example/v2.mp4",
      "https://cdn.example/v3.mp4",
    ],
  );
  assert.deepEqual(
    expandUrlSequence("https://cdn.example/r[3-1].bin"),
    [
      "https://cdn.example/r3.bin",
      "https://cdn.example/r2.bin",
      "https://cdn.example/r1.bin",
    ],
  );
  assert.equal(expandUrlSequence("https://cdn.example/x[01-250].zip").length, 0);
  assert.match(urlSequenceHint("https://cdn.example/file[01-03].zip"), /3 URLs/);
});

test("clipboard extension filters keep magnets and listed kinds", () => {
  assert.deepEqual(parseClipboardExtensions(" .ZIP, mp4;iso iso "), ["zip", "mp4", "iso"]);
  assert.equal(clipboardExtensionAllowed("https://a.test/a.zip", ["zip"]), true);
  assert.equal(clipboardExtensionAllowed("https://a.test/a.mp4", ["zip"]), false);
  assert.equal(clipboardExtensionAllowed("magnet:?xt=urn:btih:abc", ["zip"]), true);
  assert.equal(clipboardExtensionAllowed("https://a.test/a.zip", []), true);
  assert.deepEqual(
    filterClipboardUrls(
      ["https://a.test/a.zip", "https://a.test/b.mp4", "magnet:?xt=urn:btih:x"],
      ["zip"],
    ),
    ["https://a.test/a.zip", "magnet:?xt=urn:btih:x"],
  );
});

test("mirror URLs skip the primary and non-http lines", () => {
  assert.deepEqual(
    parseMirrorUrls(
      "https://a.test/a.zip\nhttps://mirror.test/a.zip\nnot-a-url",
      "https://a.test/a.zip",
    ),
    ["https://mirror.test/a.zip"],
  );
});

test("quiet mode skips the browser confirm sheet", () => {
  assert.equal(quietCaptureSkipsConfirm(true, true), true);
  assert.equal(quietCaptureSkipsConfirm(false, false), true);
  assert.equal(quietCaptureSkipsConfirm(false, true), false);
});

test("quiet mode can pin captures to a category folder without smart folders", () => {
  const cats = [{ id: "archives", name: "Archives", folder: "Archives" }];
  assert.equal(findCategoryById(cats, "archives")?.folder, "Archives");
  assert.equal(
    quietCaptureDir({
      quietMode: true,
      quietCategoryId: "archives",
      categories: cats,
      downloadDir: "/Downloads",
      fallbackDir: "/Downloads",
    }),
    "/Downloads/Archives",
  );
  assert.equal(
    quietCaptureDir({
      quietMode: true,
      quietCategoryId: "",
      categories: cats,
      downloadDir: "/Downloads",
      fallbackDir: "/Downloads",
    }),
    "/Downloads",
  );
  assert.equal(
    quietCaptureDir({
      quietMode: false,
      quietCategoryId: "archives",
      categories: cats,
      downloadDir: "/Downloads",
      fallbackDir: "/Downloads",
    }),
    "/Downloads",
  );
});

test("speed-limit scope sentences stay distinct for row and mode caps", () => {
  assert.match(formatSpeedLimitScope({ perDownloadBytes: 1024 }), /own cap/i);
  assert.match(formatSpeedLimitScope({ modeBytes: 2048, mode: "light" }), /Traffic mode/);
  assert.match(formatSpeedLimitScope({}), /No per-download cap/);
});

test("housekeeping offers retry-all and clear-completed only when they do something", () => {
  assert.deepEqual(housekeepingActions({ failed: 1, failedSelected: 1, completed: 0 }), []);
  assert.deepEqual(
    housekeepingActions({ failed: 1, failedSelected: 0, completed: 2 }).map((item) => item.action),
    ["retry-all", "clear-completed"],
  );
  assert.equal(housekeepingActions({ failed: 3, failedSelected: 3 })[0].label, "Retry All Failed");
});

test("a restart says how much was already on disk", () => {
  assert.equal(formatRestartResumeNote(""), "");
  assert.match(formatRestartResumeNote("12.0 MB"), /Resumed after a restart — 12.0 MB/);
});

test("media output names and merge gaps say what the file will be", () => {
  assert.equal(formatMediaOutputName({ title: "Talk", ext: "mkv" }), "Talk.mkv");
  assert.equal(formatMediaOutputName({ title: "", ext: "" }), "video");
  assert.equal(formatUnsupportedMerge({ canMerge: true, bestHeight: 1080 }), "");
  assert.match(formatUnsupportedMerge({ canMerge: false, bestHeight: 2160 }), /2160p/);
  assert.match(formatUnsupportedMerge({ canMerge: false, bestHeight: 2160 }), /ffmpeg/i);
  assert.match(formatUnplayableMediaNote(), /live or segmented/);
  assert.match(formatPlaylistRuleNote("best"), /tallest/);
  assert.match(formatPlaylistRuleNote("720"), /720p/);
  assert.match(formatPlaylistRuleNote("audio"), /Sound only/);
  assert.equal(formatPlaylistRuleNote(""), "");
});

test("a stalled or failed torrent says what to do next", () => {
  const stalled = {
    bittorrent: {},
    status: "active",
    totalLength: "100",
    completedLength: "10",
    downloadSpeed: "0",
    connections: "0",
  };
  assert.match(formatTorrentNextStep(stalled), /pause and resume/i);
  assert.match(formatTorrentNextStep({ bittorrent: {}, status: "error" }), /Retry/);
  assert.equal(formatTorrentNextStep({ status: "error" }), "");
  assert.match(formatTrackerSummary(0, 2), /none have a peer/);
  assert.match(formatTrackerSummary(3, 1), /reaching someone/);
  assert.match(formatTrackerSummary(0, 0), /No trackers/);
});

test("slow is active with peers but almost no speed", () => {
  const base = {
    bittorrent: {},
    status: "active",
    totalLength: "1000",
    completedLength: "100",
    downloadSpeed: "512",
    connections: "3",
  };
  assert.equal(isSlowDownload(base), true);
  assert.equal(isSlowDownload({ ...base, downloadSpeed: "2048" }), false);
  assert.equal(isSlowDownload({ ...base, connections: "0" }), false);
});

test("priority summary names the tier still waiting", () => {
  const files = [
    { index: 1, length: 10, completedLength: 10, priority: "high" },
    { index: 2, length: 10, completedLength: 0, priority: "normal" },
  ];
  // Only default Normal left pending — not a custom layout.
  assert.equal(prioritySummary(files), null);
  files[0].completedLength = 0;
  assert.equal(prioritySummary(files)?.label, "High first");
  // Mix of Normal and Low (no High) is custom.
  files[0].priority = "low";
  assert.equal(prioritySummary(files)?.label, "Custom files");
});

test("bulk priority maps every file or only checked ones", () => {
  const files = [
    { index: 1, priority: "normal" },
    { index: 2, priority: "normal" },
  ];
  assert.deepEqual(bulkPriorityMap(files, "all-high"), { 1: "high", 2: "high" });
  assert.deepEqual(bulkPriorityMap(files, "checked-low", [2]), { 1: "normal", 2: "low" });
});

test("recovery hints name a next step for common errors", () => {
  assert.match(recoveryNextStep({ status: "error", errorCode: "24" }), /Settings/i);
  assert.match(recoveryNextStep({ status: "error", errorCode: "9" }), /disk/i);
  assert.equal(recoveryNextStep({ status: "active" }), "");
});

test("the welcome sheet names the starter categories, or the ones already saved", () => {
  const starter = formatSetupCategoryHint([]);
  assert.match(starter, /Video, Music, Documents, and Archives to start/);
  assert.match(starter, /Settings/);
  assert.match(starter, /download folder/);
  assert.match(formatSetupCategoryHint(null), /Video, Music, Documents, and Archives/);
  assert.match(formatSetupCategoryHint([{ name: "Video" }, { name: "Music" }, { name: "Documents" }, { name: "Archives" }]), /to start/);
  const custom = formatSetupCategoryHint([{ name: "ISOs" }, { name: "Work" }]);
  assert.match(custom, /ISOs and Work/);
  assert.equal(/to start/.test(custom), false);
  assert.match(formatSetupCategoryHint([{ name: "Films" }]), /Films — the folders you set up/);
});

test("turning categories on seeds starters only when the list is empty", () => {
  const starters = [{ id: "video", name: "Video", extensions: ["mp4"] }];
  const keptOff = setupCategoriesPatch({
    enabled: false,
    categories: [{ id: "iso", name: "ISOs" }],
    starters,
  });
  assert.equal(keptOff.smartFolders, false);
  assert.equal(keptOff.categories[0].id, "iso");
  const seeded = setupCategoriesPatch({ enabled: true, categories: [], starters });
  assert.equal(seeded.smartFolders, true);
  assert.equal(seeded.categories[0].name, "Video");
  assert.deepEqual(seeded.categories[0].extensions, ["mp4"]);
  assert.notEqual(seeded.categories[0].extensions, starters[0].extensions);
  const kept = setupCategoriesPatch({
    enabled: true,
    categories: [{ id: "iso", name: "ISOs", extensions: ["iso"] }],
    starters,
  });
  assert.equal(kept.smartFolders, true);
  assert.deepEqual(kept.categories, [{ id: "iso", name: "ISOs", extensions: ["iso"] }]);
});

test("Linux first-run presents the Omarchy checklist", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  assert.match(html, /Linux \/ Omarchy: four quick checks/);
  assert.match(html, /New downloads go here/);
  assert.match(html, /closing the window hides Garia/i);
  assert.match(html, /chrome:\/\/extensions/);
  assert.match(html, /Browser-Capture\.md/);
  assert.match(html, /github\.com\/fabimc\/garia#linux/);
  assert.match(html, /id="setup-settings"/);
  assert.match(html, /id="setup-help"/);
  assert.doesNotMatch(css, /setup-generic|setup-linux-only/);
});

test("Help keeps its body keyboard-scrollable within the sheet", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  const main = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  assert.match(html, /class="modal-body help-body" role="region" aria-label="Help topics" tabindex="0"/);
  assert.match(main, /openOverlay\(helpOverlay,\s*\{\s*focus:\s*helpOverlay\.querySelector\("\.help-body"\)/);
  assert.match(css, /html:not\(\.in-app\) #help-overlay \.modal\s*\{[^}]*max-height:/);
  assert.doesNotMatch(css, /html\.in-app #help-overlay \.modal\s*\{/, "in-app Help uses the shared sheet max-height");
  assert.match(css, /#help-overlay \.modal-footer\s*\{[^}]*flex-shrink:\s*0/);
  assert.match(css, /#help-overlay \.help-body\s*\{[^}]*overflow:\s*auto;[^}]*min-height:\s*0/);
});

test("notification permission message is shown only when permission is denied", () => {
  assert.equal(
    notificationPermissionMessage(false),
    "Desktop notifications are blocked. Allow notifications for Garia in system settings.",
  );
  assert.equal(notificationPermissionMessage(true), null);
});

test("Settings checks the notification service and reports failures", async () => {
  const source = readFileSync(new URL("./settings.js", import.meta.url), "utf8");
  const start = source.indexOf("async function checkNotificationPermission()");
  const end = source.indexOf("\nfunction showPane(", start);
  assert.ok(start >= 0 && end > start);
  const functions = source.slice(start, end).replace(
    'await import("./parity.js")',
    "await Promise.resolve({ notificationPermissionMessage: permissionMessageHelper })",
  );
  const errors = [];
  let saved = 0;
  let calls = 0;
  let cleared = 0;
  let available = false;
  const context = {
    settingsNotify: { checked: true },
    settings: { notifyOnComplete: false },
    window: { __TAURI__: { notification: {
      isPermissionGranted: async () => true,
    } } },
    invoker: () => async (command) => {
      assert.equal(command, "check_notification_service");
      calls++;
      if (!available) throw "notification daemon unavailable";
    },
    permissionMessageHelper: notificationPermissionMessage,
    showError: (message) => errors.push(message),
    hideError: () => { cleared++; },
    persistSettings: async () => { saved++; },
    console: { error: () => {} },
  };
  vm.createContext(context);
  vm.runInContext(functions, context);

  await context.checkNotificationPermission();
  assert.match(errors.pop(), /notification daemon unavailable/);
  await context.persistNotificationPreference();
  assert.match(errors.pop(), /notification daemon unavailable/);
  assert.equal(context.settingsNotify.checked, false);
  assert.equal(saved, 0);

  const previousClears = cleared;
  await context.persistNotificationPreference();
  assert.equal(cleared, previousClears + 1);
  assert.equal(saved, 1);

  available = true;
  context.settingsNotify.checked = true;
  await context.persistNotificationPreference();
  assert.equal(saved, 2);
  assert.equal(calls, 3);
  assert.equal(context.settingsNotify.checked, true);
});

// Folx parity §5–§6: tags, destinations, organize menu, queue groups, schedule review.

test("tags normalize, parse, and summarize for the row", () => {
  assert.equal(normalizeTag("  Work  "), "Work");
  assert.equal(normalizeTag("a".repeat(50)).length, 40);
  assert.deepEqual(parseTagList("Work, home;Work\nISO"), ["Work", "home", "ISO"]);
  assert.equal(tagSummary(["Work"]), "Work");
  assert.equal(tagSummary(["Work", "Home"]), "Work, Home");
  assert.equal(tagSummary(["Work", "Home", "ISO"]), "Work +2");
});

test("tag maps add, replace, and remove without inventing empty entries", () => {
  let map = setTagsOnMap({}, ["a", "b"], "Work, Home", "set");
  assert.deepEqual(tagsOfGid(map, "a"), ["Work", "Home"]);
  map = setTagsOnMap(map, ["a"], "ISO", "add");
  assert.deepEqual(tagsOfGid(map, "a"), ["Work", "Home", "ISO"]);
  map = setTagsOnMap(map, ["a"], "home", "remove");
  assert.deepEqual(tagsOfGid(map, "a"), ["Work", "ISO"]);
  map = setTagsOnMap(map, ["b"], "", "set");
  assert.deepEqual(tagsOfGid(map, "b"), []);
  assert.equal(map.has("b"), false);
  assert.deepEqual(filterGidsByTag(map, "Work"), ["a"]);
});

test("saved destinations resolve under the download folder or as absolute paths", () => {
  const abs = normalizeDestination({ name: "ISOs", path: "/Volumes/ISOs" });
  assert.equal(abs.name, "ISOs");
  assert.equal(applyDestinationChoice("/Users/me/Downloads", abs), "/Volumes/ISOs");
  assert.equal(
    applyDestinationChoice("/Users/me/Downloads", { name: "Video", path: "Video" }),
    "/Users/me/Downloads/Video",
  );
  assert.equal(applyDestinationChoice("/Users/me/Downloads", { path: "" }), "/Users/me/Downloads");
  assert.match(destinationSummary(abs), /ISOs/);
  assert.equal(containingFolderOf({ path: "/a/b/c.iso" }), "/a/b");
  assert.equal(containingFolderOf({ dir: "/a/b/" }), "/a/b");
  assert.equal(containingFolderOf({}), "");
});

test("path reveal reports missing paths and unavailable file managers", async () => {
  const errors = [];
  await revealPath("", async () => {}, (err) => errors.push(err.message));
  await revealPath("/tmp/file.zip", null, (err) => errors.push(err.message));
  assert.deepEqual(errors, [
    "No file path is available yet.",
    "The system file manager is unavailable.",
  ]);
});

test("path reveal reports opener failures and reveals valid paths", async () => {
  const errors = [];
  const paths = [];
  await revealPath("/tmp/missing.zip", async () => {
    throw new Error("file manager rejected the path");
  }, (err) => errors.push(err.message));
  await revealPath("/tmp/file.zip", async (path) => paths.push(path), () => {
    assert.fail("successful reveal should not report an error");
  });
  assert.deepEqual(errors, ["file manager rejected the path"]);
  assert.deepEqual(paths, ["/tmp/file.zip"]);
});

test("organize menu offers category, destination, tag, and containing-folder verbs", () => {
  assert.deepEqual(organizeMenuExtras({ selected: 0 }), []);
  const full = organizeMenuExtras({
    selected: 2,
    hasCategories: true,
    hasDestinations: true,
    canOpenContaining: true,
    hasTagsOnSelection: true,
  }).map((item) => item.action);
  assert.deepEqual(full, [
    "open-containing",
    "set-category",
    "clear-category",
    "set-destination",
    "add-tag",
    "remove-tag",
    "clear-tags",
  ]);
  assert.deepEqual(
    organizeMenuExtras({ selected: 1, hasCategories: false, hasDestinations: false })
      .map((item) => item.action),
    ["add-tag"],
  );
});

test("queue groups keep Active/Queued/Paused/Seeding aligned with scan chips", () => {
  assert.equal(queueGroupMeta("active").sectionLabel, "Active");
  assert.equal(queueGroupMeta("active").sidebarTitle, "Active");
  assert.equal(queueGroupMeta("waiting").sectionLabel, "Queued");
  assert.equal(queueGroupMeta("paused").scanKey, "paused");
  assert.equal(queueGroupMeta("seeding").sidebarFilter, "seeding");
  assert.equal(queueGroupMeta("merging").sidebarFilter, "active");
  // removed must not map to "all" — tally.all is pre-seeded, so "all" would
  // double-count removed rows in the All Downloads badge.
  assert.equal(queueGroupMeta("removed").sidebarFilter, "removed");
  assert.notEqual(queueGroupMeta("removed").sidebarFilter, "all");
});

test("scheduled queue rows and review copy surface holds across relaunches", () => {
  const rows = scheduledQueueRows(
    [
      { gid: "1", status: "paused", name: "later" },
      { gid: "2", status: "paused", name: "soon" },
      { gid: "3", status: "active", name: "running" },
    ],
    { heldGids: ["1"], starts: { 2: 1_700_000_000_000 } },
  );
  assert.equal(rows.length, 2);
  assert.equal(rows[0].gid, "2");
  assert.equal(rows[0].reason, "start-at");
  assert.equal(rows[1].reason, "held");
  const empty = scheduleReviewSummary([], { windowEnabled: true, windowOpen: false, windowLabel: "2:00 AM" });
  assert.match(empty.label, /Window shut until 2:00 AM/);
  assert.match(empty.title, /relaunch/i);
  const held = scheduleReviewSummary(rows, { queueStopped: true });
  assert.equal(held.count, 2);
  assert.match(held.label, /2 held/);
  assert.match(held.title, /relaunch/i);
  assert.match(schedulePersistHint({ hasStartAt: true }), /start time survives/);
  assert.match(schedulePersistHint({ queueStopped: true }), /stays stopped/);
});

test("queue bulk extras appear for mixed multi-select housekeeping", () => {
  assert.deepEqual(queueBulkExtras({ selected: 1, active: 1 }), []);
  assert.deepEqual(
    queueBulkExtras({
      selected: 4,
      active: 1,
      waiting: 1,
      paused: 1,
      completed: 1,
      failed: 0,
    }).map((item) => item.action),
    ["stop", "resume", "clear-selected-completed"],
  );
  assert.ok(
    queueBulkExtras({ selected: 3, seeding: 1, active: 2 })
      .some((item) => item.action === "unseed"),
  );
});

// Folx parity §7–§9

test("torrent file filter matches name, extension, and selection", () => {
  const files = [
    { index: 1, path: "/t/Video/a.mkv", selected: "true" },
    { index: 2, path: "/t/Video/b.mp4", selected: "true" },
    { index: 3, path: "/t/Extras/readme.txt", selected: "false" },
  ];
  assert.equal(torrentFileFilter(files, { query: "mkv" }).length, 1);
  assert.equal(torrentFileFilter(files, { ext: "mp4" })[0].index, 2);
  assert.equal(torrentFileFilter(files, { selectedOnly: true }).length, 2);
  assert.equal(torrentFileFilter(files, { selectedOnly: true, selectedIndices: [3] }).length, 1);
});

test("torrent bulk priority actions cover every map key when files are checked", () => {
  assert.deepEqual(torrentBulkPriorityActions({ fileCount: 1 }), []);
  assert.deepEqual(
    torrentBulkPriorityActions({ fileCount: 5, checkedCount: 0 }).map((i) => i.action),
    ["all-high", "all-normal", "all-low", "all-off"],
  );
  assert.ok(
    torrentBulkPriorityActions({ fileCount: 5, checkedCount: 2 })
      .some((i) => i.action === "checked-normal"),
  );
  assert.equal(normalizeBulkPriorityAction("high"), "all-high");
  assert.equal(normalizeBulkPriorityAction("checked-low"), "checked-low");
  assert.equal(normalizeBulkPriorityAction(""), "");
});

test("torrent next step and health note cover weak, metainfo, and seeding", () => {
  const meta = {
    bittorrent: {},
    status: "active",
    totalLength: "0",
    completedLength: "0",
    downloadSpeed: "0",
    connections: "0",
    seeder: "false",
  };
  assert.match(formatTorrentNextStep(meta), /metainfo/i);
  assert.match(
    formatTorrentNextStep({ ...meta, seeder: undefined }),
    /metainfo/i,
  );
  assert.equal(
    formatTorrentNextStep({ ...meta, seeder: "true" }),
    "",
  );
  assert.match(
    formatTorrentNextStep({ bittorrent: {}, status: "seeding" }),
    /Stop Seeding/i,
  );
  const weak = torrentHealth({ seeders: 0, leechers: 2, peers: 2 });
  assert.equal(weak.label, "Weak");
  const note = formatTorrentHealthNote({
    bittorrent: {},
    status: "active",
    totalLength: "100",
    completedLength: "10",
    downloadSpeed: "0",
    connections: "2",
  }, weak);
  assert.match(note, /Weak/);
  assert.match(note, /pause and resume/i);
});

test("quality choice kinds and row explain lines name merge vs one file", () => {
  assert.equal(qualityChoiceKind({ formats: [{}, {}], label: "1080p" }), "merge");
  assert.equal(qualityChoiceKind({ formats: [{}], label: "Audio" }), "audio");
  assert.equal(qualityChoiceKind({ formats: [{}], label: "720p" }), "complete");
  assert.match(formatQualityChoiceDetail({ kind: "merge", ext: "mkv" }), /merged/i);
  assert.match(formatQualityChoiceDetail({ kind: "complete", ext: "mp4" }), /one file/i);
  assert.match(
    formatMediaRowExplain({ title: "Talk", ext: "mkv", kind: "merge", height: 1080 }),
    /Talk\.mkv · 1080p · merged/,
  );
});

test("embedded media collection puts meta and players ahead of download links", () => {
  const urls = collectEmbeddedMediaUrls({
    metaVideos: ["https://cdn.test/og.mp4"],
    media: ["https://cdn.test/player.mp4"],
    streamUrls: ["https://cdn.test/live.m3u8"],
    downloadHrefs: ["https://cdn.test/file.zip"],
    srcsetUrls: ["https://cdn.test/poster.jpg"],
  });
  assert.deepEqual(urls.slice(0, 3), [
    "https://cdn.test/og.mp4",
    "https://cdn.test/player.mp4",
    "https://cdn.test/live.m3u8",
  ]);
  assert.deepEqual(
    captureTargetsFromPage({
      pageUrl: "https://ex.test/watch",
      links: ["https://ex.test/next"],
      metaVideos: ["https://cdn.test/og.mp4"],
      media: ["https://cdn.test/player.mp4"],
    }),
    ["https://cdn.test/og.mp4", "https://cdn.test/player.mp4", "https://ex.test/next"],
  );
});

test("a magnet's metadata download and its follow-up are one row", () => {
  const magnet = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny";
  const fetching = collapseMagnetDownloads([{
    gid: "meta",
    status: "active",
    totalLength: "20800",
    completedLength: "1000",
    infoHash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
    files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny", uris: [{ uri: magnet }] }],
  }]);
  assert.equal(fetching.rows.length, 1);
  assert.equal(fetching.rows[0].gid, "meta");
  assert.equal(fetching.rows[0].fetchingMetadata, true);
  assert.equal(fetching.rows[0].displayName, "Big Buck Bunny");
  assert.equal(fetching.rows[0].totalLength, "0");
  assert.equal(announcesCompletion(fetching.rows[0]), false);
  assert.equal(magnetDisplayName({ files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny.torrent" }] }), "Big Buck Bunny");

  const doneMeta = {
    gid: "meta",
    status: "complete",
    totalLength: "20800",
    completedLength: "20800",
    followedBy: ["real"],
    infoHash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
    files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny.torrent", uris: [{ uri: magnet }] }],
  };
  const real = {
    gid: "real",
    status: "active",
    totalLength: "1000",
    completedLength: "10",
    following: "meta",
    infoHash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
    bittorrent: { mode: "single", info: { name: "Big Buck Bunny" } },
    files: [{ path: "/tmp/Big Buck Bunny.mp4", uris: [] }],
  };
  const other = {
    gid: "other",
    status: "active",
    files: [{ path: "/tmp/a.zip", uris: [{ uri: "https://a.test/a.zip" }] }],
  };
  const folded = collapseMagnetDownloads([real, doneMeta, other]);
  assert.deepEqual(folded.rows.map((row) => row.gid), ["real", "other"]);
  assert.equal(folded.rows[0].magnetUri, magnet);
  assert.equal(folded.rows[0].metadataGid, "meta");
  assert.equal(folded.rows[0].fetchingMetadata, undefined);
  assert.deepEqual(folded.handoffs, [{ from: "meta", to: "real" }]);
  assert.deepEqual(folded.forget, ["meta"]);
  assert.equal(announcesCompletion(doneMeta), false);
  assert.equal(announcesCompletion(folded.rows[0]), false);

  const waiting = collapseMagnetDownloads([doneMeta]);
  assert.equal(waiting.rows.length, 1);
  assert.equal(waiting.rows[0].gid, "meta");
  assert.equal(waiting.rows[0].fetchingMetadata, true);
  assert.notEqual(waiting.rows[0].status, "complete");
  assert.equal(announcesCompletion(waiting.rows[0]), false);
  assert.deepEqual(waiting.forget, []);

  const stray = collapseMagnetDownloads([{
    gid: "old",
    status: "complete",
    files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny.torrent", uris: [] }],
  }]);
  assert.equal(stray.rows.length, 0);
  assert.deepEqual(stray.forget, ["old"]);

  const failed = collapseMagnetDownloads([{
    gid: "meta",
    status: "error",
    errorCode: "27",
    files: [{ path: "/tmp/[METADATA]x", uris: [{ uri: magnet }] }],
  }]);
  assert.equal(failed.rows.length, 1);
  assert.equal(failed.rows[0].status, "error");
  assert.equal(failed.rows[0].magnetUri, magnet);
  assert.equal(failed.rows[0].displayName, "Big Buck Bunny");
  assert.equal(failed.rows[0].displayName.includes("[METADATA]"), false);
  assert.equal(failed.forget.length, 0);

  const paused = collapseMagnetDownloads([{
    gid: "meta",
    status: "paused",
    files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny", uris: [{ uri: magnet }] }],
  }]);
  assert.equal(paused.rows[0].status, "paused");
  assert.equal(paused.rows[0].displayName, "Big Buck Bunny");

  const failedTorrent = collapseMagnetDownloads([
    {
      gid: "meta",
      status: "complete",
      followedBy: ["real"],
      files: [{ path: "/tmp/[METADATA]Big+Buck+Bunny.torrent", uris: [{ uri: magnet }] }],
    },
    {
      gid: "real",
      status: "error",
      errorCode: "13",
      errorMessage: "File already exists, but a control file (*.aria2) does not exist.",
      following: "meta",
      infoHash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
      bittorrent: { mode: "single", info: { name: "Big Buck Bunny" } },
      files: [{ path: "/tmp/Big Buck Bunny.mp4", uris: [] }],
    },
  ]);
  assert.equal(failedTorrent.rows.length, 1);
  assert.equal(failedTorrent.rows[0].gid, "real");
  assert.equal(failedTorrent.rows[0].status, "error");
  assert.equal(failedTorrent.rows[0].magnetUri, magnet);
  assert.equal(failedTorrent.forget.length, 1);
  assert.equal(failedTorrent.forget[0], "meta");

  assert.equal(
    diskConflictLabel("File /Users/me/Downloads/Big Buck Bunny.mp4 exists, but a control file (*.aria2) does not exist."),
    "File already exists",
  );
  assert.equal(diskConflictLabel("Resource not found"), "");
});

test("desktop housekeeping matches Download menu verbs", () => {
  assert.deepEqual(
    desktopHousekeepingItems({ failed: 2, completed: 1 }).map((i) => i.label),
    ["Retry Failed", "Clear Completed"],
  );
  const failedEmpty = formatEmptyQueueState({ filter: "error", hasAnyDownloads: true, modNHint: "Ctrl+N" });
  assert.equal(failedEmpty.title, "No failed downloads");
  assert.equal(failedEmpty.action?.id, "new-download");
  assert.match(failedEmpty.sub, /Ctrl\+N|Drop a link/);
  assert.equal(formatEmptyQueueState({ filter: "complete", hasAnyDownloads: true }).action?.id, "open-folder");
});

test("download state text meets contrast on selected rows in both color schemes", () => {
  const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  const light = styles.match(/:root\s*\{([^}]*)\}/)?.[1];
  const dark = styles.match(/@media \(prefers-color-scheme: dark\)\s*\{\s*:root\s*\{([^}]*)\}/)?.[1];
  assert.ok(light);
  assert.ok(dark);

  const color = (block, name) => {
    const value = block.match(new RegExp(`--${name}:\\s*(#[\\da-f]{6})\\s*;`, "i"))?.[1];
    assert.ok(value, `missing --${name}`);
    return value;
  };
  const rgb = (hex) => [1, 3, 5].map((index) => Number.parseInt(hex.slice(index, index + 2), 16));
  const luminance = (hex) => {
    const channels = rgb(hex).map((value) => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722;
  };
  const contrast = (foreground, background) => {
    const [high, low] = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
    return (high + 0.05) / (low + 0.05);
  };
  const mix = (foreground, background, percentage) => {
    const foregroundRgb = rgb(foreground);
    const backgroundRgb = rgb(background);
    return `#${backgroundRgb.map((channel, index) =>
      Math.round(channel * (1 - percentage) + foregroundRgb[index] * percentage)
        .toString(16).padStart(2, "0"),
    ).join("")}`;
  };

  // Read the selected / hover-selected tints from the stylesheet so the guard
  // follows any change to the row highlight.
  const selectedTints = [/\.dl-item\.is-selected\s*\{([^}]*)\}/, /\.dl-item\.is-selected:hover\s*\{([^}]*)\}/]
    .map((rule) => {
      const percentage = styles.match(rule)?.[1]
        .match(/color-mix\(in srgb, var\(--state-active\) (\d+)%, var\(--bg\)\)/)?.[1];
      assert.ok(percentage, `missing selected-row tint for ${rule}`);
      return Number(percentage) / 100;
    });

  for (const [mode, block] of [["light", light], ["dark", dark]]) {
    const background = color(block, "bg");
    const selected = [0, ...selectedTints].map((percentage) =>
      percentage === 0 ? background : mix(color(block, "state-active"), background, percentage),
    );
    // --warning colors Stalled / Slow status text, which also sits on selected rows.
    for (const name of ["state-active-text", "state-queued", "state-done", "state-failed", "warning"]) {
      const foreground = color(block, name);
      for (const rowBackground of selected) {
        assert.ok(
          contrast(foreground, rowBackground) >= 4.5,
          `${mode} --${name} must reach 4.5:1 on ${rowBackground}`,
        );
      }
    }
  }
});

test("tray actions use the single global menu dispatcher", () => {
  const source = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const tray = source.split("fn install_status_item(")[1].split("#[cfg(test)]")[0];
  const dispatcher = source.split("app.on_menu_event(")[1].split("spawn_clipboard_watch")[0];
  const shared = ["new-download", "pause-all", "resume-all", "stop-queue", "start-queue",
    "retry-failed", "clear-completed", "open-folder"];
  const forwarded = dispatcher.split('"new-download"')[1].split("=> {")[0];

  assert.equal((source.match(/\bon_menu_event\s*\(/g) || []).length, 1);
  for (const id of [...shared, "show-window", "quit"]) {
    assert.ok(tray.includes(`with_id("${id}"`), `missing tray item ${id}`);
  }
  for (const id of shared.slice(1)) assert.ok(forwarded.includes(`"${id}"`), `missing action ${id}`);
  assert.match(dispatcher, /bring_to_front\(app\);\s*let _ = app\.emit\("menu", event\.id\(\)\.as_ref\(\)\);/);
  assert.match(dispatcher, /"show-window"\s*=>\s*bring_to_front\(app\)/);
  assert.match(dispatcher, /"quit"\s*=>\s*app\.exit\(0\)/);
});

test("app menu Quit is a custom Ctrl+Q item on the shared quit path", () => {
  const source = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const menu = source.split("fn install_menu(")[1].split("fn install_status_item(")[0];
  const appMenu = menu.split('SubmenuBuilder::new(app, "Garia")')[1].split(".build()?;")[0];
  const dispatcher = source.split("app.on_menu_event(")[1].split("spawn_clipboard_watch")[0];

  // muda's predefined Quit is unsupported on GTK: greyed out, no accelerator.
  assert.doesNotMatch(appMenu, /\.quit\(\)/);
  assert.match(appMenu, /\.item\(&quit\)/);
  assert.match(menu, /MenuItemBuilder::with_id\("quit", "Quit"\)\s*\.accelerator\("CmdOrCtrl\+Q"\)/);
  assert.match(dispatcher, /"quit"\s*=>\s*app\.exit\(0\)/);
});

test("a poll completes an interrupted large-list filter without repeating clean passes", async () => {
  const source = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  const filter = source.slice(source.indexOf("async function applyFilterAsync("), source.indexOf("// Assigned from DOMContentLoaded"));
  const poll = source.slice(source.indexOf("async function poll(listEl)"), source.indexOf("async function pollAndSync()"));

  for (const [needle, activeFilter, expected] of [
    ["file-49", "all", 11],
    ["", "all", 500],
    ["", "active", 0],
  ]) {
    const classes = (...initial) => {
      const values = new Set(initial);
      return {
        contains: (value) => values.has(value),
        add: (value) => values.add(value),
        remove: (value) => values.delete(value),
        toggle(value, force) {
          if (force) values.add(value);
          else values.delete(value);
        },
      };
    };
    const downloads = Array.from({ length: 500 }, (_, i) => ({ gid: String(i), status: "paused" }));
    const rows = downloads.map((dl, i) => ({
      dataset: { gid: dl.gid, status: dl.status, name: `file-${i}.bin` },
      classList: classes("dl-item", ...(needle ? [] : ["hidden"])),
    }));
    const sectionCount = { textContent: "" };
    const section = {
      dataset: { section: "paused" },
      classList: classes("dl-section"),
      querySelector: () => sectionCount,
    };
    const listEl = {
      children: [section, ...rows],
      classList: classes(),
      querySelectorAll: () => rows,
    };
    const elements = {
      "view-count": { textContent: "" },
      "empty-state": { classList: classes() },
      "empty-title": {},
      "empty-sub": {},
    };
    let resume;
    let yields = 0;
    let applied = 0;
    const errors = [];
    const noop = () => {};
    const context = vm.createContext({
      listEl, nameFilter: needle, activeFilter,
      filterDirty: false, filterGeneration: 0, filterPending: false, pollDomLock: null,
      LARGE_LIST_THRESHOLD: 64, timeSlice: () => ({ spent: () => true, renew: noop }),
      document: { hidden: false, getElementById: (id) => elements[id] || null },
      window: {}, console: { error: (error) => errors.push(error) },
      yieldToPaint: () => ++yields === 1 ? new Promise((resolve) => { resume = resolve; }) : Promise.resolve(),
      sidebarViewOf: (status) => status,
      formatEmptyQueueState: () => ({ title: "", sub: "" }),
      modGlyph: () => "", connState: "ok", schedule: {}, settings: {},
      onFilterApplied: () => { applied++; },
      fetchLists: async () => ({ active: [], waiting: downloads, stopped: [] }),
      loadSchedule: noop, setConn: noop, renderSchedule: noop, renderQueueToggle: noop,
      withSeeding: (dl) => dl, rawPaths: new Map(), learnOptions: noop,
      optionsAsked: new Set(), rowLimits: new Map(), rowChecksums: new Map(), rowReferrers: new Map(),
      rememberMagnets: noop, collapseJobs: (dl) => dl,
      collapseMagnetDownloads: (dl) => ({ rows: dl, handoffs: [], forget: [] }),
      rememberedMagnet: noop, removing: new Set(), runPendingMerges: noop,
      activeCategories: () => [], snapshot: new Map(), firstPoll: false,
      announcesCompletion: () => false, isTorrent: () => false, categoryIdFor: noop,
      rowEls: new Map(rows.map((row) => [row.dataset.gid, row])), updateItemEl: noop,
      pollQueued: true, prunePackages: noop, categoryMemo: new Map(), downloadTags: new Map(),
      statusRank: () => 0, sectionEl: () => section, reorderHold: true,
      sectionEls: new Map([["paused", section]]), renderCounts: noop, syncStatusItem: noop,
      advanceFilePriorities: noop, refreshDetail: noop,
    });
    vm.runInContext(`${filter}\n${poll}`, context);
    const interrupted = context.applyFilterAsync(listEl);
    assert.equal(typeof resume, "function");
    await context.poll(listEl);
    resume();
    await interrupted;

    assert.deepEqual(errors, []);
    assert.equal(rows.filter((row) => !row.classList.contains("hidden")).length, expected);
    assert.equal(elements["view-count"].textContent, `${expected} items`);
    assert.equal(sectionCount.textContent, expected);
    assert.equal(section.classList.contains("hidden"), activeFilter !== "all" || expected === 0);
    assert.equal(applied, 1);
    await context.poll(listEl);
    assert.equal(applied, 1);
  }
});

test("finished rows from earlier runs come back only where aria2 has none", () => {
  const old = { gid: "old", status: "complete" };
  const seeding = { gid: "seed", status: "complete" };
  const again = { gid: "again", status: "complete" };
  const stopped = [{ gid: "again", status: "complete" }, { gid: "now", status: "complete" }];
  const live = [{ gid: "seed", status: "active", seeder: "true" }];

  const merged = withHistory(stopped, live, [old, seeding, again]);
  assert.deepEqual(merged.map((dl) => dl.gid), ["old", "again", "now"]);
  assert.equal(merged[1], stopped[0], "aria2's own row wins");

  assert.equal(withHistory(stopped, live, []), stopped);
  assert.equal(withHistory(stopped, live, undefined), stopped);
  assert.equal(withHistory(stopped, [], [again]), stopped);
});

test("open download folder invokes the directory-only native command", async () => {
  const source = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  const body = source.split("  function openDownloadFolder() {")[1].split("\n  const listenMenu")[0];
  const calls = [];
  const errors = [];
  const settings = { downloadDir: "/tmp/downloads" };
  const context = {
    settings,
    window: { __TAURI__: { core: { invoke: async (...args) => { calls.push(args); } } } },
    failed: (...args) => errors.push(args),
  };
  vm.runInNewContext(`function openDownloadFolder() {${body}\nopenDownloadFolder()`, context);
  assert.equal(calls[0][0], "open_folder");
  assert.equal(calls[0][1].path, "/tmp/downloads");
  settings.downloadDir = "";
  context.openDownloadFolder();
  assert.equal(calls.length, 1);
  assert.equal(errors[0][0], "Couldn't open the download folder");
  settings.downloadDir = "/tmp/downloads";
  context.window.__TAURI__.core.invoke = async () => { throw new Error("unavailable"); };
  context.openDownloadFolder();
  await new Promise((resolve) => setImmediate(resolve));
  assert.match(errors[1][1].message, /unavailable/);
});

test("folder actions never use the webview's openPath", () => {
  const source = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  const containing = source.slice(source.indexOf('if (action === "open-containing")'), source.indexOf('if (action === "set-category")'));
  assert.match(containing, /invoke\("open_folder", \{ path: folder \}\)/);
  assert.doesNotMatch(source, /opener\?\.openPath/);
  const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  assert.match(lib, /\n\s+open_folder,\n/);
});

test("text colors keep 4.5:1 on the surfaces they sit on, in both themes", () => {
  const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  const tokens = (block) => Object.fromEntries(
    [...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, name, value]) => [name, value.trim()]));
  const [light, dark] = css.split("@media (prefers-color-scheme: dark) {");
  const themes = { light: tokens(light), dark: { ...tokens(light), ...tokens(dark.split("\nhtml,")[0]) } };
  const luminance = (hex) => {
    const full = hex.length === 4 ? hex.replace(/[^#]/g, "$&$&") : hex;
    const [r, g, b] = [1, 3, 5].map((i) => {
      const v = parseInt(full.slice(i, i + 2), 16) / 255;
      return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  for (const [theme, all] of Object.entries(themes)) {
    const color = (name) => {
      const value = all[name];
      const other = /^var\(--([\w-]+)\)$/.exec(value)?.[1];
      return other ? color(other) : value;
    };
    for (const [text, surfaces] of [
      ["on-accent", ["accent-fill", "accent-fill-hover", "danger", "danger-hover"]],
      ["accent-text", ["bg", "sidebar-bg", "surface"]],
      ["text", ["bg", "sidebar-bg", "surface"]],
      ["muted", ["bg", "sidebar-bg", "surface"]],
    ]) {
      for (const surface of surfaces) {
        const [a, b] = [color(text), color(surface)].map(luminance).sort((x, y) => y - x);
        const ratio = (a + 0.05) / (b + 0.05);
        assert.ok(ratio >= 4.5, `${theme}: --${text} on --${surface} is ${ratio.toFixed(2)}`);
      }
    }
  }
});

test("every view's own columns fit the list, down to the narrowest window", () => {
  const main = readFileSync(new URL("./main.js", import.meta.url), "utf8");
  const part = (from, to) => main.slice(main.indexOf(from), main.indexOf(to, main.indexOf(from)));
  const code = part("const COLUMNS = [", "const COLUMNS_KEY") + part("const ROOMY", "let listWidth")
    + part("const COL_GAP_MIN", "function columnChosen") + part("function colTracks", "function rootFontPx");
  const { views, need, densityFor } = vm.runInNewContext(`${code}
    ({ views: VIEW_COLUMN_DEFAULTS, densityFor, need(ids, density, reasons) {
      const tracks = colTracks(ids, density, reasons);
      return narrowest(tracks, 16) + COL_GAP_MIN * (tracks.length - 1);
    } })`);
  // 416: the list beside the inspector in the narrowest window that docks it.
  for (const width of [416, 562, 720, 826, 1200]) {
    for (const [view, ids] of Object.entries(views)) {
      const density = densityFor(width, ids, ids, view === "error");
      assert.ok(need(ids, density, view === "error") <= width, `${view} at ${width}px`);
    }
  }
  assert.equal(densityFor(826, views.all, views.all, false), 0);
  // One more column than fits is shown and scrolls; it does not hide the rest.
  assert.equal(densityFor(826, [...views.all, "source", "category"], views.all, false), 0);
});

test("logo icons have matching sizes, transparency, and shared artwork", () => {
  const groups = [
    [16, "extensions/garia/icons/16.png", "site/assets/favicon-16.png"],
    [32, "extensions/garia/icons/32.png", "site/assets/favicon-32.png", "src-tauri/icons/32x32.png"],
    [48, "extensions/garia/icons/48.png"],
    [64, "site/assets/favicon-64.png"],
    [96, "src/assets/logo.png"],
    [128, "extensions/garia/icons/128.png", "src-tauri/icons/128x128.png"],
    [256, "src-tauri/icons/128x128@2x.png"],
    [512, "site/assets/icon-512.png", "src-tauri/icons/icon.png"],
    [1024, "app-icon.png"],
    ...[30, 44, 71, 89, 107, 142, 150, 284, 310].map((size) =>
      [size, `src-tauri/icons/Square${size}x${size}Logo.png`]),
    [50, "src-tauri/icons/StoreLogo.png"],
  ];
  for (const [size, ...paths] of groups) {
    const images = paths.map((path) => readFileSync(new URL(`../${path}`, import.meta.url)));
    for (const image of images) {
      assert.equal(image.readUInt32BE(16), size);
      assert.equal(image.readUInt32BE(20), size);
      assert.equal(image[25], 6, "PNG must have an alpha channel");
      assert.deepEqual(image, images[0]);
    }
  }
});
