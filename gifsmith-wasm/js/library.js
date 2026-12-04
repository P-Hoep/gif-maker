// Gifsmith library persistence: imported clips are kept in IndexedDB (this browser only,
// never uploaded) so they come back next session. Per-clip edits (trim, crop, captions),
// the clip order and the selected clip are a small JSON record in localStorage.

const DB_NAME = "gifsmith-library";
const STORE = "clips";
const STATE_KEY = "gifsmith_wasm_library_v1";

let dbPromise = null;

function openDb() {
  if (!dbPromise) {
    dbPromise = new Promise((resolve, reject) => {
      const req = indexedDB.open(DB_NAME, 1);
      req.onupgradeneeded = () => req.result.createObjectStore(STORE, { keyPath: "key" });
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    dbPromise.catch(() => {
      dbPromise = null;
    });
  }
  return dbPromise;
}

async function withStore(mode, fn) {
  const db = await openDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, mode);
    const req = fn(tx.objectStore(STORE));
    tx.oncomplete = () => resolve(req ? req.result : undefined);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error || new Error("Storage transaction aborted."));
  });
}

export function newClipKey() {
  if (crypto.randomUUID) return crypto.randomUUID();
  return Date.now().toString(36) + Math.random().toString(36).slice(2);
}

/** Stores a clip's file. Rejects with a readable message when storage is full. */
export async function libraryPut(key, file) {
  try {
    // Ask the browser not to evict the library under storage pressure (best effort).
    await navigator.storage?.persist?.();
  } catch {}
  try {
    await withStore("readwrite", (s) =>
      s.put({ key, name: file.name, type: file.type, lastModified: file.lastModified, blob: file, savedAt: Date.now() }),
    );
  } catch (err) {
    const quota = err && (err.name === "QuotaExceededError" || /quota/i.test(String(err.message)));
    throw new Error(quota ? "Browser storage is full." : String((err && err.message) || err));
  }
}

export async function libraryDelete(key) {
  await withStore("readwrite", (s) => s.delete(key));
}

/** Returns [{ key, file }] for every stored clip. */
export async function libraryLoad() {
  const rows = (await withStore("readonly", (s) => s.getAll())) || [];
  return rows
    .filter((r) => r && r.blob)
    .map((r) => ({ key: r.key, file: new File([r.blob], r.name, { type: r.type, lastModified: r.lastModified }) }));
}

export function libraryStateGet() {
  try {
    return localStorage.getItem(STATE_KEY) || "";
  } catch {
    return "";
  }
}

export function libraryStateSet(json) {
  try {
    localStorage.setItem(STATE_KEY, json);
  } catch {}
}
