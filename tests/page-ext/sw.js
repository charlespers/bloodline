// Standalone test service worker providing the daemon `link` contract
// until the panel builder's sw.js + link.js are merged.
import { start as startPage, dispatchPageAction } from './sw-page.js';
import { StreamingPng } from './page/png-stitch.js';

const calls = [];
const mockHandlers = new Map();
let nativePort = null;
let nativeReqId = 0;
const pendingNative = new Map();

function ensureNative() {
  if (nativePort) return nativePort;
  nativePort = chrome.runtime.connectNative('io.bloodline');
  nativePort.onMessage.addListener((msg) => {
    if (msg && msg.id && pendingNative.has(msg.id)) {
      const { resolve, reject } = pendingNative.get(msg.id);
      pendingNative.delete(msg.id);
      if (msg.error) reject(new Error(msg.error.message || msg.error.code));
      else resolve(msg.ok);
    }
  });
  nativePort.onDisconnect.addListener(() => {
    const err = chrome.runtime.lastError ? chrome.runtime.lastError.message : 'Native host disconnected';
    for (const [, p] of pendingNative) p.reject(new Error(err));
    pendingNative.clear();
    nativePort = null;
  });
  return nativePort;
}

const link = {
  async call(op, arg) {
    calls.push({ op, arg, at: Date.now() });
    if (mockHandlers.has(op)) {
      return await mockHandlers.get(op)(arg);
    }
    if (globalThis.__blUseNative) {
      const port = ensureNative();
      const id = ++nativeReqId;
      return await new Promise((resolve, reject) => {
        pendingNative.set(id, { resolve, reject });
        port.postMessage({ id, op, arg: arg || {} });
      });
    }
    // Lightweight in-memory fallback when native host isn't attached
    if (op === 'task.list') return globalThis.__blMockTasks || [];
    if (op === 'task.new') {
      const t = { id: 't_mock_' + calls.length, title: arg.title || 'Task', state: 'idle', arg };
      globalThis.__blMockTasks = [t, ...(globalThis.__blMockTasks || [])];
      return t;
    }
    if (op === 'task.send') return { message: calls.length };
    if (op === 'skill.list') return globalThis.__blMockSkills || [];
    if (op === 'port.list') return globalThis.__blMockPorts || [];
    if (op === 'blob.put') {
      globalThis.__blBlobs = globalThis.__blBlobs || new Map();
      const id = arg.id || ('b_mock_' + (globalThis.__blBlobs.size + 1));
      const parts = globalThis.__blBlobs.get(id) || [];
      parts.push({ at: arg.at || 0, data: arg.data, last: !!arg.last, type: arg.type, name: arg.name });
      globalThis.__blBlobs.set(id, parts);
      return { id, size: parts.reduce((n, p) => n + Math.floor(p.data.length * 3 / 4), 0) };
    }
    throw new Error(`No handler for ${op}`);
  },
  watch() {
    return () => {};
  },
};

globalThis.__blTest = {
  calls,
  mockHandlers,
  dispatchPageAction,
  StreamingPng,
  clearCalls: () => { calls.length = 0; },
  setNative: (v) => { globalThis.__blUseNative = !!v; },
};

startPage(link);
