import { svg } from '/icons.js';

const $filter = document.getElementById('filter-input');
const $clearFilter = document.getElementById('clear-filter');
const $closeBtn = document.getElementById('close-btn');
const $list = document.getElementById('gallery-list');
const $stage = document.getElementById('preview-stage');
const $ocrText = document.getElementById('ocr-text');
const $totalCount = document.getElementById('total-count');
const $footerLeft = document.getElementById('footer-left');
const $footerRight = document.getElementById('footer-right');

const $btnRemove = document.getElementById('btn-remove');
const $btnClear = document.getElementById('btn-clear');
const $btnCopyOcr = document.getElementById('btn-copy-ocr');
const $btnPin = document.getElementById('btn-pin');
const $btnReplay = document.getElementById('btn-replay');
const $btnCopy = document.getElementById('btn-copy');
const $btnSave = document.getElementById('btn-save');

document.getElementById('title-pill').innerHTML = `${svg('history', 15, 2)} <span>图片历史</span>`;
document.getElementById('search-ico').innerHTML = svg('search', 14, 2);
document.getElementById('ocr-title').innerHTML = `${svg('copy', 14, 1.9)} <span>离线识别文本</span>`;
$closeBtn.innerHTML = svg('close', 16, 2);
$btnPin.innerHTML = `${svg('play', 14, 2)} <span>贴到桌面</span>`;
$btnReplay.innerHTML = `${svg('history', 14, 1.9)} <span>回溯</span>`;
$btnCopy.innerHTML = `${svg('copy', 14, 1.9)} <span>复制原图</span>`;
$btnSave.innerHTML = `${svg('download', 14, 1.9)} <span>另存为…</span>`;

let state = null;
let composing = false;

function post(msg) {
  if (window.ipc && typeof window.ipc.postMessage === 'function') {
    window.ipc.postMessage(JSON.stringify(msg));
  }
}

function escHtml(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

// Disable default browser context menus everywhere
document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
});

const _measureCanvas = document.createElement('canvas');
const _measureCtx = _measureCanvas.getContext('2d');
function measureInputTextWidth(input) {
  if (!input.value) return 0;
  const cs = getComputedStyle(input);
  _measureCtx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
  return _measureCtx.measureText(input.value).width;
}

$filter.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.detail >= 2) return;
  const rect = $filter.getBoundingClientRect();
  const cs = getComputedStyle($filter);
  const padLeft = parseFloat(cs.paddingLeft) || 0;
  const relX = e.clientX - rect.left - padLeft + $filter.scrollLeft;
  const textW = measureInputTextWidth($filter);
  const inBlankArea = $filter.value.length === 0 || relX > textW + 8;

  const startX = e.clientX;
  const startY = e.clientY;
  let started = false;

  const cleanup = () => {
    window.removeEventListener('mousemove', onMove, true);
    window.removeEventListener('mouseup', cleanup, true);
    window.removeEventListener('blur', cleanup);
  };
  const onMove = (me) => {
    if ((me.buttons & 1) === 0) {
      cleanup();
      return;
    }
    const dx = Math.abs(me.clientX - startX);
    const dy = Math.abs(me.clientY - startY);
    const shouldDrag = inBlankArea
      ? (dx >= 4 || dy >= 4)
      : (dy >= 6 && dy > dx * 1.25);
    if (shouldDrag && !started) {
      started = true;
      cleanup();
      try {
        if (inBlankArea) {
          const end = $filter.value.length;
          $filter.setSelectionRange(end, end);
        }
        window.getSelection()?.removeAllRanges();
      } catch {}
      post({ type: 'startDrag' });
    }
  };
  window.addEventListener('mousemove', onMove, true);
  window.addEventListener('mouseup', cleanup, true);
  window.addEventListener('blur', cleanup);
});

document.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  if (e.target.closest('input, textarea, button, a, .history-card')) return;
  if (e.target.closest('[data-drag-region], .footer-bar, .pane-head')) {
    post({ type: 'startDrag' });
  }
});

$filter.addEventListener('compositionstart', () => { composing = true; });
$filter.addEventListener('compositionend', () => {
  composing = false;
  post({ type: 'filter', query: $filter.value });
});
$filter.addEventListener('input', () => {
  $clearFilter.classList.toggle('hidden', $filter.value.length === 0);
  if (!composing) post({ type: 'filter', query: $filter.value });
});
$clearFilter.addEventListener('click', () => {
  $filter.value = '';
  $clearFilter.classList.add('hidden');
  post({ type: 'filter', query: '' });
  $filter.focus();
});

$closeBtn.addEventListener('click', () => post({ type: 'close' }));
$btnPin.addEventListener('click', () => post({ type: 'pin' }));
$btnReplay.addEventListener('click', () => post({ type: 'replay' }));
$btnCopy.addEventListener('click', () => post({ type: 'copyImage' }));
$btnSave.addEventListener('click', () => post({ type: 'saveImage' }));
$btnCopyOcr.addEventListener('click', () => post({ type: 'copyOcr' }));
$btnRemove.addEventListener('click', () => post({ type: 'removeSelected' }));
$btnClear.addEventListener('click', () => post({ type: 'clearAll' }));

document.addEventListener('keydown', (e) => {
  if (composing || e.isComposing) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    post({ type: 'close' });
    return;
  }
  const activeTag = document.activeElement?.tagName;
  if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === 'c') {
    const selText = window.getSelection()?.toString() || '';
    if (activeTag === 'TEXTAREA' || activeTag === 'INPUT' || selText.length > 0) {
      return;
    }
    e.preventDefault();
    post({ type: 'copyImage' });
    return;
  }
  if (e.key === 'Enter' && activeTag !== 'TEXTAREA') {
    e.preventDefault();
    post({ type: 'pin' });
    return;
  }
  if (!state || !state.items || state.items.length === 0) return;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    const cur = state.items.findIndex((i) => i.id === state.activeId);
    const delta = e.key === 'ArrowDown' ? 1 : -1;
    const next = cur < 0 ? 0 : (cur + delta + state.items.length) % state.items.length;
    post({ type: 'select', ids: [state.items[next].id], activeId: state.items[next].id });
  }
});

function render() {
  if (!state) return;
  $totalCount.textContent = `共 ${state.totalCount} 项`;
  $footerLeft.textContent = `${state.items.length} / ${state.totalCount} 项 · Ctrl 多选`;
  $footerRight.textContent = state.status || '';

  const selectedSet = new Set(state.selectedIds || []);
  if (state.items.length === 0) {
    $list.innerHTML = `<div class="preview-empty" style="padding:36px 0;text-align:center;">${state.query ? '没有匹配的截图记录' : '暂无图片历史'}</div>`;
  } else {
    $list.innerHTML = state.items.map((item) => `
      <div class="history-card ${selectedSet.has(item.id) ? 'selected' : ''}" data-id="${escHtml(item.id)}">
        <div class="card-thumb">
          <img src="/thumb/${encodeURIComponent(item.id)}" alt="" loading="lazy" draggable="false" />
        </div>
        <div class="card-info">
          <div class="card-top-row">
            <span class="card-time">${escHtml(item.time)}</span>
            <span class="card-badge">${escHtml(item.source)}</span>
          </div>
          <div class="card-meta">${item.width} × ${item.height} · ${escHtml(item.age)}</div>
        </div>
      </div>
    `).join('');

    $list.querySelectorAll('.history-card').forEach((el) => {
      const id = el.dataset.id;
      el.addEventListener('click', (e) => {
        if (e.ctrlKey) {
          const next = new Set(selectedSet);
          if (next.has(id)) next.delete(id);
          else next.add(id);
          const arr = Array.from(next);
          post({ type: 'select', ids: arr, activeId: next.has(id) ? id : (arr[0] || null) });
        } else {
          post({ type: 'select', ids: [id], activeId: id });
        }
      });
      el.addEventListener('dblclick', () => {
        post({ type: 'select', ids: [id], activeId: id });
        post({ type: 'pin' });
      });
    });
  }

  if (state.activeId) {
    const imgUrl = `/preview/${encodeURIComponent(state.activeId)}`;
    const existing = $stage.querySelector('img');
    if (!existing || existing.dataset.id !== state.activeId) {
      $stage.innerHTML = `<img src="${imgUrl}" data-id="${escHtml(state.activeId)}" alt="预览" draggable="false" />`;
    }
  } else {
    $stage.innerHTML = `<div class="preview-empty">暂无图片记录</div>`;
  }

  $ocrText.value = state.ocrText || '';
  $btnCopyOcr.disabled = !state.canCopyOcr;
  $btnPin.disabled = !state.activeId;
  $btnCopy.disabled = !state.activeId;
  $btnSave.disabled = !state.activeId;
  $btnReplay.disabled = !state.canReplay;
  $btnRemove.disabled = selectedSet.size === 0;
  $btnClear.disabled = state.totalCount === 0;
}

window.__ptoolsHistoryReceive = (payload) => {
  if (payload.kind === 'state') {
    state = payload;
    render();
  } else if (payload.kind === 'focus') {
    $filter.focus();
  }
};

post({ type: 'ready' });
