import { svg } from '/icons.js';

const GRID_COLS = 8;

const $app = document.getElementById('app');
const $leading = document.getElementById('search-leading');
const $input = document.getElementById('search-input');
const $brandBtn = document.getElementById('brand-btn');
const $body = document.getElementById('body');
const $ctx = document.getElementById('context-menu');

let state = null;
let composing = false;
let hoverIndex = null;
let ctxState = null;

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

function closeContextMenu() {
  if (!ctxState) return;
  ctxState = null;
  $ctx.classList.add('hidden');
  $ctx.innerHTML = '';
}

// Prevent default browser context menus everywhere (custom app context menus handle their own)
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

// Allow dragging the window from the search input itself (empty area anywhere,
// blank area right of text, or vertical drag over text) while keeping click-to-focus
// and horizontal text selection intact.
function attachInputDrag(input) {
  input.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.detail >= 2) return;
    const rect = input.getBoundingClientRect();
    const cs = getComputedStyle(input);
    const padLeft = parseFloat(cs.paddingLeft) || 0;
    const relX = e.clientX - rect.left - padLeft + input.scrollLeft;
    const textW = measureInputTextWidth(input);
    const inBlankArea = input.value.length === 0 || relX > textW + 8;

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
            const end = input.value.length;
            input.setSelectionRange(end, end);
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
}

attachInputDrag($input);

// Native dragging on header, section headers, footer, and sidebar blank spaces
document.addEventListener('mousedown', (e) => {
  if (ctxState && !e.target.closest('#context-menu')) {
    closeContextMenu();
  }
  if (e.button !== 0) return;
  if (e.target.closest('input, textarea, button, a, .mode-pill, .tile, .calc-hist-row, .term-output, .calc-main-value, .calc-expr, .nav-item, .setting-row, .plugin-card, .hk-item, .hotkey-recorder, .context-menu')) {
    return;
  }
  if (e.target.closest('[data-drag-region], .section-head, .footer-bar, .prefs-sidebar, .panel-head')) {
    post({ type: 'startDrag' });
  }
});

$brandBtn.addEventListener('click', () => {
  closeContextMenu();
  post({ type: 'toggleMenu' });
  $input.focus();
});

$input.addEventListener('compositionstart', () => {
  composing = true;
});
$input.addEventListener('compositionend', () => {
  composing = false;
  post({ type: 'input', text: $input.value });
});
$input.addEventListener('input', () => {
  if (!composing) {
    post({ type: 'input', text: $input.value });
  }
});

// Global keyboard shortcuts matching PRODUCT.md 100%
document.addEventListener('keydown', (e) => {
  if (composing || e.isComposing) return;
  if (!state) return;

  // When recording a hotkey, the native low-level hook handles keys; prevent browser actions.
  if (state.recording) {
    e.preventDefault();
    return;
  }

  const isHome = state.page === 'home';
  const isSearch = isHome && state.mode === 'search';
  const isCalc = isHome && state.mode === 'calculator';
  const isTerm = isHome && state.mode === 'terminal';
  const isPlugins = state.page === 'plugins';
  const ctrl = e.ctrlKey && !e.altKey;

  if (ctxState && e.key === 'Escape') {
    e.preventDefault();
    closeContextMenu();
    return;
  }

  // Ctrl+R: refresh application index
  if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'r') {
    e.preventDefault();
    post({ type: 'refresh' });
    return;
  }

  // Tab: open/toggle preferences menu, preserving mode & input
  if (e.key === 'Tab') {
    e.preventDefault();
    closeContextMenu();
    post({ type: 'toggleMenu' });
    return;
  }

  // Backspace on empty tool input leaves calculator/terminal mode
  if ((e.key === 'Backspace' || e.key === 'Delete') && isHome && state.mode !== 'search' && $input.value === '') {
    e.preventDefault();
    post({ type: 'leaveMode' });
    return;
  }

  // Escape
  if (e.key === 'Escape') {
    e.preventDefault();
    closeContextMenu();
    post({ type: 'escape' });
    return;
  }

  if (isPlugins && catalogTab === 'discover' && ['ArrowUp','ArrowDown','Enter','Delete'].includes(e.key)) {
    e.preventDefault();
    if (e.key === 'Enter' && !ctrl) $body.querySelector('.catalog-item.selected button:not(:disabled)')?.click();
    if (e.key.startsWith('Arrow')) {
      discoverIndex += e.key === 'ArrowDown' ? 1 : -1;
      renderPreferences(); $body.querySelector('.catalog-item.selected')?.scrollIntoView({block:'nearest'});
    }
    return;
  }
  // Plugin page shortcuts: Ctrl+Enter toggle, Ctrl+Shift+Delete uninstall
  if (isPlugins && ctrl && !e.shiftKey && e.key === 'Enter') {
    e.preventDefault();
    post({ type: 'pluginToggle' });
    return;
  }
  if (isPlugins && ctrl && e.shiftKey && e.key === 'Delete') {
    e.preventDefault();
    post({ type: 'pluginUninstall' });
    return;
  }

  // Calculator shortcuts
  if (isCalc) {
    if (ctrl && !e.shiftKey && e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'calcFill' });
      return;
    }
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'e') {
      e.preventDefault();
      post({ type: 'calcCopyExpr' });
      return;
    }
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      post({ type: 'copyResult' });
      return;
    }
    if (ctrl && !e.shiftKey && e.key.toLowerCase() === 't') {
      e.preventDefault();
      post({ type: 'calcGrouping' });
      return;
    }
    if (e.key === 'ArrowDown' || (ctrl && e.key.toLowerCase() === 'j')) {
      e.preventDefault();
      post({ type: 'historyStep', delta: 1 });
      return;
    }
    if (e.key === 'ArrowUp' || (ctrl && e.key.toLowerCase() === 'k')) {
      e.preventDefault();
      post({ type: 'historyStep', delta: -1 });
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'execute' });
      return;
    }
  }

  // Terminal shortcuts
  if (isTerm) {
    if (ctrl && !e.shiftKey && e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'termAdmin' });
      return;
    }
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      post({ type: 'copyResult' });
      return;
    }
    if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'l') {
      e.preventDefault();
      post({ type: 'termClear' });
      return;
    }
    if (e.altKey && !e.ctrlKey && e.key.toLowerCase() === 't') {
      e.preventDefault();
      post({ type: 'termOpen' });
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'execute' });
      return;
    }
    return;
  }

  // Search Grid shortcuts
  if (isSearch) {
    if (ctrl && !e.shiftKey && e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'appAction', op: 'admin' });
      return;
    }
    if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'o') {
      e.preventDefault();
      post({ type: 'appAction', op: 'location' });
      return;
    }
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      post({ type: 'appAction', op: 'copyPath' });
      return;
    }

    const count = state.rows ? state.rows.length : 0;
    if (count > 0) {
      if (e.key === 'ArrowDown' || (ctrl && e.key.toLowerCase() === 'j')) {
        e.preventDefault();
        const cur = state.selected ?? 0;
        const next = count <= GRID_COLS ? (cur + 1) % count : (cur + GRID_COLS < count ? cur + GRID_COLS : cur % GRID_COLS);
        post({ type: 'select', index: next });
        return;
      }
      if (e.key === 'ArrowUp' || (ctrl && e.key.toLowerCase() === 'k')) {
        e.preventDefault();
        const cur = state.selected ?? 0;
        let next;
        if (count <= GRID_COLS) {
          next = (cur + count - 1) % count;
        } else if (cur >= GRID_COLS) {
          next = cur - GRID_COLS;
        } else {
          const col = cur % GRID_COLS;
          const lastRow = Math.floor((count - 1) / GRID_COLS);
          next = Math.min(lastRow * GRID_COLS + col, count - 1);
        }
        post({ type: 'select', index: next });
        return;
      }
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
        const atEnd = $input.selectionStart === $input.selectionEnd && $input.selectionEnd === $input.value.length;
        const cur = state.selected ?? 0;
        if ($input.value.length === 0 || (e.key === 'ArrowRight' && atEnd) || (e.key === 'ArrowLeft' && atEnd && cur > 0)) {
          e.preventDefault();
          const next = e.key === 'ArrowRight' ? (cur + 1) % count : (cur + count - 1) % count;
          post({ type: 'select', index: next });
          return;
        }
      }
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      post({ type: 'execute' });
      return;
    }
    return;
  }

  // Embedded image history: the search input filters by time / source / OCR text.
  if (state.page === 'history') {
    const h = state.history || { items: [] };
    const histItems = h.items || [];
    if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'c') {
      const activeTag = document.activeElement?.tagName;
      const selText = window.getSelection()?.toString() || '';
      if (activeTag === 'TEXTAREA' || activeTag === 'INPUT' || selText.length > 0) return;
      e.preventDefault();
      post({ type: 'imageHistoryAction', op: 'copyImage' });
      return;
    }
    if (e.key === 'Enter' && document.activeElement?.tagName !== 'TEXTAREA') {
      e.preventDefault();
      post({ type: 'imageHistoryAction', op: 'pin' });
      return;
    }
    if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && histItems.length > 0 && document.activeElement !== $input) {
      e.preventDefault();
      const cur = histItems.findIndex((i) => i.id === h.activeId);
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      const next = cur < 0 ? 0 : (cur + delta + histItems.length) % histItems.length;
      post({ type: 'imageHistorySelect', ids: [histItems[next].id], activeId: histItems[next].id });
      return;
    }
    return;
  }

  // Preferences Center list navigation
  const count = state.rows ? state.rows.length : 0;
  if (count > 0) {
    if (e.key === 'ArrowDown' || (ctrl && e.key.toLowerCase() === 'j')) {
      e.preventDefault();
      post({ type: 'select', index: ((state.selected ?? 0) + 1) % count });
      return;
    }
    if (e.key === 'ArrowUp' || (ctrl && e.key.toLowerCase() === 'k')) {
      e.preventDefault();
      post({ type: 'select', index: ((state.selected ?? 0) + count - 1) % count });
      return;
    }
  }
  if (e.key === 'Enter') {
    e.preventDefault();
    post({ type: 'execute' });
  }
});

function renderLeading() {
  const pill = state.pill;
  if (!pill) {
    $leading.innerHTML = `<span class="search-icon">${svg('search', 19, 1.9)}</span>`;
    return;
  }
  $leading.innerHTML = `
    <button type="button" class="mode-pill" id="mode-pill-btn" title="点击返回">
      ${svg(pill.icon, 14, 1.9)}
      <span>${escHtml(pill.label)}</span>
      <span class="pill-close">${svg('close', 12, 2.2)}</span>
    </button>
  `;
  document.getElementById('mode-pill-btn').addEventListener('click', () => {
    post({ type: 'pillClick' });
    $input.focus();
  });
}

function renderGrid() {
  const rows = state.rows || [];
  const sel = state.selected ?? 0;

  if (rows.length === 0) {
    if (!state.query.trim()) {
      $body.classList.add('hidden');
      $body.innerHTML = '';
      return;
    }
    $body.classList.remove('hidden');
    $body.innerHTML = `
      <div class="grid-view">
        <div class="empty-state">
          <div class="empty-title">未找到与“${escHtml(state.query.trim())}”匹配的应用或指令</div>
          <div class="empty-sub">试试输入 = 开始计算，输入 > 运行终端命令，或按 Tab 打开偏好设置</div>
        </div>
        ${renderFooter(state.status || '', 'Tab 偏好设置 · Esc 关闭')}
      </div>
    `;
    return;
  }

  $body.classList.remove('hidden');
  const title = state.query.trim() ? '最佳匹配' : '最近使用';
  const activeItem = rows[hoverIndex ?? sel] || rows[sel] || rows[0];
  const footerLeft = activeItem
    ? (activeItem.path || (activeItem.subtitle ? `${activeItem.title} · ${activeItem.subtitle}` : activeItem.title))
    : (state.status || '');

  const tilesHtml = rows
    .map((row, idx) => {
      const isSelected = idx === sel;
      const iconHtml = row.iconUrl
        ? `<div class="tile-icon-wrap"><img src="${escHtml(row.iconUrl)}" alt="" draggable="false" onerror="this.parentElement.classList.add('fallback');this.replaceWith(document.createRange().createContextualFragment(this.dataset.fb))" data-fb="${escHtml(svg(row.iconKind || 'app', 20, 1.75))}" /></div>`
        : `<div class="tile-icon-wrap fallback ${row.danger ? 'danger' : ''}">${svg(row.iconKind || 'app', 20, 1.75)}</div>`;
      return `
        <button
          type="button"
          class="grid-tile ${isSelected ? 'selected' : ''}"
          data-idx="${idx}"
          title="${escHtml(row.path || row.subtitle || row.title)}"
        >
          ${iconHtml}
          <span class="tile-label">${escHtml(row.title)}</span>
        </button>
      `;
    })
    .join('');

  $body.innerHTML = `
    <div class="grid-view">
      <div class="grid-header">
        <span class="grid-title">${title} <span class="count-chip">${rows.length}</span></span>
        <span class="grid-hint">方向键选择 · 单击启动 · 右键更多操作</span>
      </div>
      <div class="icon-grid" id="icon-grid">${tilesHtml}</div>
      <div class="footer-bar">
        <div class="footer-left" id="grid-footer-left">${escHtml(footerLeft)}</div>
        <div class="footer-right">
          <span class="hint-item"><span class="kbd-mini">Enter</span> 启动</span>
          <span class="hint-item"><span class="kbd-mini">Ctrl+Enter</span> 管理员</span>
          <span class="hint-item"><span class="kbd-mini">Tab</span> 偏好设置</span>
        </div>
      </div>
    </div>
  `;

  const $grid = document.getElementById('icon-grid');
  const $footerLeft = document.getElementById('grid-footer-left');

  $grid.querySelectorAll('.grid-tile').forEach((el) => {
    const idx = Number(el.dataset.idx);
    el.addEventListener('mouseenter', () => {
      hoverIndex = idx;
      const r = rows[idx];
      if (r && $footerLeft) {
        $footerLeft.textContent = r.path || (r.subtitle ? `${r.title} · ${r.subtitle}` : r.title);
      }
    });
    el.addEventListener('mouseleave', () => {
      hoverIndex = null;
      const r = rows[sel];
      if (r && $footerLeft) {
        $footerLeft.textContent = r.path || (r.subtitle ? `${r.title} · ${r.subtitle}` : r.title);
      }
    });
    el.addEventListener('click', () => {
      closeContextMenu();
      post({ type: 'selectAndExecute', index: idx });
    });
    el.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      post({ type: 'select', index: idx });
      post({ type: 'requestContextMenu', index: idx, x: e.clientX, y: e.clientY });
    });
  });

  const selectedEl = $grid.querySelector('.grid-tile.selected');
  if (selectedEl) {
    selectedEl.scrollIntoView({ block: 'nearest' });
  }
}

function renderFooter(left, right) {
  return `
    <div class="footer-bar">
      <div class="footer-left">${escHtml(left)}</div>
      <div class="footer-right">${escHtml(right)}</div>
    </div>
  `;
}

function renderCalculator() {
  $body.classList.remove('hidden');
  const c = state.calc;
  const valClass = c.error ? 'is-error' : !c.hasValue ? 'is-placeholder' : '';
  const convHtml = (c.conversions || [])
    .map((item) => `<span class="conv-chip">${escHtml(item)}</span>`)
    .join('');
  const historyRows = (c.history || [])
    .map((h, i) => `
      <div class="calc-history-row ${c.historySelection === i ? 'selected' : ''}" data-hidx="${i}">
        <span class="calc-history-expr">${svg('history', 14, 1.8)}<span>${escHtml(h.expr)}</span></span>
        <span class="calc-history-val">${escHtml(h.value)}</span>
      </div>
    `)
    .join('');

  $body.innerHTML = `
    <div class="calc-view">
      <div class="calc-hero">
        <div class="calc-main">
          <div class="calc-value-row">
            <div class="calc-value ${valClass}">${escHtml(c.output)}</div>
            ${c.hasValue ? '<span class="dec-badge">DEC</span>' : ''}
          </div>
          <div class="calc-expr">${escHtml(c.expressionLine)}</div>
          ${convHtml ? `<div class="calc-conversions">${convHtml}</div>` : ''}
        </div>
        <div class="calc-actions">
          <button type="button" class="btn btn-sm" id="btn-calc-expr" ${c.hasValue ? '' : 'disabled'}>复制算式</button>
          <button type="button" class="btn btn-sm btn-primary" id="btn-calc-copy" ${c.hasValue ? '' : 'disabled'}>${c.copied ? '已复制 ✓' : '复制结果'}</button>
          <button type="button" class="btn btn-sm" id="btn-calc-fill">置入计算</button>
          <button type="button" class="btn btn-sm" id="btn-calc-group">${c.grouping ? '千分位：开' : '千分位：关'}</button>
        </div>
      </div>

      <div class="calc-history-head">
        <span class="grid-title">计算历史 <span class="count-chip">${(c.history || []).length}</span></span>
        ${(c.history || []).length > 0 ? '<button type="button" class="btn btn-sm btn-ghost" id="btn-calc-clear">清空历史</button>' : ''}
      </div>

      <div class="calc-history-list" id="calc-history-list">
        ${historyRows || '<div class="empty-state"><div class="empty-sub">按 Enter 复制计算结果后自动记入历史</div></div>'}
      </div>

      <div class="footer-bar">
        <div class="footer-left">实时精确计算 · 支持 pi、e、括号与常用数学函数</div>
        <div class="footer-right">
          <span class="hint-item"><span class="kbd-mini">Enter</span> 复制</span>
          <span class="hint-item"><span class="kbd-mini">Ctrl+T</span> 千分位</span>
          <span class="hint-item"><span class="kbd-mini">Esc</span> 返回</span>
        </div>
      </div>
    </div>
  `;

  document.getElementById('btn-calc-copy')?.addEventListener('click', () => { post({ type: 'execute' }); $input.focus(); });
  document.getElementById('btn-calc-expr')?.addEventListener('click', () => { post({ type: 'calcCopyExpr' }); $input.focus(); });
  document.getElementById('btn-calc-fill')?.addEventListener('click', () => { post({ type: 'calcFill' }); $input.focus(); });
  document.getElementById('btn-calc-group')?.addEventListener('click', () => { post({ type: 'calcGrouping' }); $input.focus(); });
  document.getElementById('btn-calc-clear')?.addEventListener('click', () => { post({ type: 'calcClearHistory' }); $input.focus(); });

  document.querySelectorAll('.calc-history-row').forEach((el) => {
    const idx = Number(el.dataset.hidx);
    el.addEventListener('click', () => {
      post({ type: 'historySelect', index: idx });
      $input.focus();
    });
    el.addEventListener('dblclick', () => {
      post({ type: 'historyFill', index: idx });
      $input.focus();
    });
  });
}

function renderTerminal() {
  $body.classList.remove('hidden');
  const t = state.terminal;
  const pillCls = t.running ? 'running' : t.error ? 'error' : t.hasResult ? '' : 'idle';

  $body.innerHTML = `
    <div class="term-view">
      <div class="term-toolbar">
        <div class="term-status">
          <span class="status-pill ${pillCls}">${escHtml(t.badge)}</span>
          <span class="term-meta">${escHtml(t.meta)}</span>
        </div>
        <div class="term-actions">
          <button type="button" class="btn btn-sm btn-primary" id="btn-term-run" ${t.canRun ? '' : 'disabled'}>${svg('play', 13, 2)} 运行</button>
          <button type="button" class="btn btn-sm" id="btn-term-copy" ${t.canCopy ? '' : 'disabled'}>${svg('copy', 13, 1.8)} 复制输出</button>
          <button type="button" class="btn btn-sm" id="btn-term-admin">${svg('shield', 13, 1.8)} 管理员</button>
          <button type="button" class="btn btn-sm" id="btn-term-open">${svg('external', 13, 1.8)} 外部终端</button>
          <button type="button" class="btn btn-sm btn-ghost" id="btn-term-clear">清空</button>
        </div>
      </div>
      <div class="term-output-wrap">
        <div class="term-output ${t.error ? 'is-error' : ''}" id="term-output">${escHtml(t.output)}</div>
      </div>
      <div class="footer-bar">
        <div class="footer-left">工作目录：${escHtml(t.cwd)}</div>
        <div class="footer-right">
          <span class="hint-item"><span class="kbd-mini">Enter</span> 执行</span>
          <span class="hint-item"><span class="kbd-mini">Ctrl+Shift+C</span> 复制</span>
          <span class="hint-item"><span class="kbd-mini">Ctrl+Enter</span> 管理员</span>
        </div>
      </div>
    </div>
  `;

  document.getElementById('btn-term-run')?.addEventListener('click', () => { post({ type: 'execute' }); $input.focus(); });
  document.getElementById('btn-term-copy')?.addEventListener('click', () => { post({ type: 'copyResult' }); $input.focus(); });
  document.getElementById('btn-term-admin')?.addEventListener('click', () => { post({ type: 'termAdmin' }); $input.focus(); });
  document.getElementById('btn-term-open')?.addEventListener('click', () => { post({ type: 'termOpen' }); $input.focus(); });
  document.getElementById('btn-term-clear')?.addEventListener('click', () => { post({ type: 'termClear' }); $input.focus(); });
}

function renderKeycaps(binding, recording) {
  if (recording) {
    return `<span class="keycap-empty">请直接按下新快捷键…</span>`;
  }
  if (!binding || binding === '未绑定' || binding === '未设置') {
    return `<span class="keycap-empty">未绑定</span>`;
  }
  if (binding === ',') return `<span class="keycap last">逗号 ,</span>`;
  if (binding === '.') return `<span class="keycap last">句号 .</span>`;
  const parts = binding.split('+').map((p) => p.trim()).filter(Boolean);
  return parts
    .map((p, i) => {
      const sep = i > 0 ? `<span class="keycap-plus">+</span>` : '';
      return `${sep}<span class="keycap ${i === parts.length - 1 ? 'last' : ''}">${escHtml(p)}</span>`;
    })
    .join('');
}

let catalogTab = 'installed';
let onlyAvailable = false;
let discoverIndex = 0;
const catalogNames = { applications: '应用启动', capture: '截图与贴图' };
const centerPost = (op, id = '') => post({ type: 'center', op, id });

function updateAvailable(pkg, version) {
  if (!pkg?.version || !version || !/^\d+\.\d+\.\d+$/.test(version)) return false;
  const old = version.split('.').map(Number);
  for (const [i, n] of pkg.version.split('.').map(Number).entries()) {
    if (n !== old[i]) return n > old[i];
  }
  return false;
}

function storeItem(p, index) {
  const c = state.center;
  const id = p.id;
  const installed = c.installed[id];
  const incompatible = c.listing.incompatible.includes(id);
  const error = c.failures.includes(id);
  const job = c.jobs[id];
  const upgrade = c.owned.includes(id) && updateAvailable(p, installed);
  const actionable = !installed || upgrade;
  const manage = installed && !job && (!upgrade || !c.online || incompatible);
  const label = manage ? '管理' : job && !error ? '取消' : error ? '重试' : upgrade ? '更新' : '安装';
  const op = manage ? 'manage' : job && !error ? 'cancel' : 'install';
  const disabled = !manage && (state.busy || (op !== 'cancel' && (incompatible || !c.online || !p.version || c.loading)));
  const icon = id === 'capture' ? '<svg width="23" height="23" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M4 9V4h5m6 0h5v5m0 6v5h-5M9 20H4v-5"/><circle cx="12" cy="12" r="4"/></svg>' : svg(id === 'applications' ? 'grid' : 'plugins', 22);
  const size = p.size ? ' · ' + (p.size / 1048576).toFixed(2) + ' MB' : '';
  const detail = incompatible ? '需要兼容的主程序版本 · 最低 v' + p.min_host : job ||
    (installed ? '已安装 v' + installed + size : p.version ? '官方插件' + size : '检查更新后可获取插件信息');
  return `<article class="plugin-card catalog-item ${index === discoverIndex && catalogTab === 'discover' ? 'selected' : ''}" data-store-index="${index}">
    <div class="plugin-top"><div class="plugin-icon store-icon">${icon}</div>
      <div class="plugin-meta">
        <div class="plugin-name-row"><span class="plugin-name">${escHtml(p.name)}</span>${p.version ? '<span class="plugin-ver">v' + escHtml(p.version) + '</span>' : ''}</div>
        <div class="plugin-sub ${error ? 'store-error' : ''}">${escHtml(detail)}</div>
      </div>
      <button class="btn btn-sm ${actionable && op === 'install' ? 'btn-primary' : ''}" data-center="${op}" data-id="${escHtml(id)}" ${disabled ? 'disabled' : ''}>
        ${svg(manage ? 'settings' : op === 'cancel' ? 'close' : 'download',14)}${label}
      </button>
    </div>
    ${p.description ? '<div class="plugin-desc">' + escHtml(p.description) + '</div>' : ''}
    ${p.notes ? '<details><summary>更新说明</summary>' + escHtml(p.notes) + '</details>' : ''}
  </article>`;
}

function renderCenter(rows, selected) {
  const c = state.center;
  const packages = c.listing.packages;
  const discover = catalogTab === 'discover';
  const q = state.query.trim().toLowerCase();
  const matches = p => [p.id,p.name,p.description,...(p.keywords || [])].join(' ').toLowerCase().includes(q);
  const defaults = Object.entries(catalogNames).filter(([id]) => !packages[id]).map(([id,name]) => ({id,name}));
  const available = [...Object.values(packages),...defaults].filter(p => matches(p) && (!onlyAvailable || !c.installed[p.id]));
  discoverIndex = Math.max(0, Math.min(discoverIndex, available.length - 1));
  let html = '';
  if (discover) {
    html = available.map(storeItem).join('');
  } else {
    html = rows.map((p,i) => {
      const id = escHtml(p.pluginId);
      const owned = c.owned.includes(p.pluginId);
      const pkg = packages[p.pluginId];
      const update = owned && c.online && !c.listing.incompatible.includes(p.pluginId) && updateAvailable(pkg,p.version);
      const auto = !c.manual.includes(p.pluginId);
      const job = c.jobs[p.pluginId];
      const disable = state.busy ? 'disabled' : '';
      return `<article class="plugin-card ${i===selected ? 'selected' : ''}" data-pidx="${i}">
        <div class="plugin-top">
          <div class="plugin-icon">${p.iconUrl ? '<img src="' + escHtml(p.iconUrl) + '" alt="" draggable="false"/>' : svg('plugins',20)}</div>
          <div class="plugin-meta">
            <div class="plugin-name-row"><span class="plugin-name">${escHtml(p.title)}</span><span class="plugin-ver">v${escHtml(p.version)}</span></div>
            <div class="plugin-sub">${owned ? '官方' : '本地'} · ${escHtml(p.subtitle)}</div>
          </div>
          <button class="toggle ${p.enabled ? 'on' : ''}" role="switch" aria-checked="${p.enabled}" data-toggle-id="${id}" title="${p.enabled ? '停用' : '启用'}插件 (Ctrl+Enter)" ${disable}></button>
        </div>
        ${p.description ? '<div class="plugin-desc">' + escHtml(p.description) + '</div>' : ''}
        <div class="plugin-actions">
          ${owned ? `<button class="store-auto" role="checkbox" aria-checked="${auto}" data-center="auto" data-id="${id}" ${disable}><span>${auto ? svg('check',12,2.5) : ''}</span>自动更新</button>` : ''}
          ${job ? '<span class="job-label" title="'+escHtml(job)+'">'+escHtml(job)+'</span>' : ''}
          ${update && (!job || c.failures.includes(p.pluginId)) ? `<button class="btn btn-sm btn-primary" title="${escHtml(pkg.notes || '')}" data-center="install" data-id="${id}" ${disable}>更新至 ${escHtml(pkg.version)}</button>` : ''}
          <button class="btn btn-sm btn-ghost" data-hotkeys-id="${id}">${svg('keyboard',14)}快捷键管理</button>
          <button class="btn btn-sm btn-ghost btn-danger" data-uninstall-id="${id}" ${disable}>${svg('trash',14)}卸载</button>
        </div>
      </article>`;
    }).join('');
    html += [...new Set([...c.missing,...Object.keys(c.jobs)])].filter(id => !c.installed[id])
      .map(id => packages[id] || {id,name:catalogNames[id] || id}).filter(matches).map(storeItem).join('');
  }
  return `<div class="prefs-header store-head">
    <nav class="store-tabs"><button data-section="installed" class="${discover ? '' : 'active'}">已安装 <span>${Object.keys(c.installed).length}</span></button>
      <button data-section="discover" class="${discover ? 'active' : ''}">发现</button></nav>
    <div class="store-tools">${discover ? '<button class="btn btn-sm btn-ghost" id="available-filter">'+ (onlyAvailable ? '显示全部' : '仅未安装') +'</button>' : ''}
      <button class="btn btn-sm" id="btn-install-plugin" ${state.busy ? 'disabled' : ''}>${svg('plus',14,2)}安装本地插件</button>
    </div></div>
    <div class="prefs-scroll store-list">${html || '<div class="empty-state"><div class="empty-title">暂无匹配的插件</div></div>'}</div>
    <div class="store-footer"><span>${escHtml(c.message || (c.private ? '原自定义更新源已暂停' : (Object.keys(packages).length ? '正在显示缓存目录' : '尚未获取插件目录') + (c.automatic ? '' : ' · 自动检查已关闭')))}</span>
      <button class="btn btn-sm btn-ghost" data-center="check" ${c.loading ? 'disabled' : ''}>${svg('refresh',14)}${c.private ? '切换官方源' : '检查更新'}</button>
    </div>`;
}

function renderPreferences() {
  const previousScroll = $body.querySelector(".store-list")?.scrollTop || 0;
  $body.classList.remove('hidden');
  const activeTab = state.page === 'plugins' || state.page === 'plugin'
    ? 'plugins'
    : state.page === 'settings'
      ? 'settings'
      : 'general';

  let contentHtml = '';
  const rows = state.rows || [];
  const sel = state.selected ?? 0;

  if (state.page === 'plugins') {
    contentHtml = renderCenter(rows,sel);
  } else if (state.page === 'settings' || state.page === 'plugin') {
    const isPlugin = state.page === 'plugin';
    const current = rows[sel] || null;
    const listHtml = rows.length === 0
      ? `<div class="empty-state"><div class="empty-sub">${state.query ? '没有匹配的快捷键动作' : '此插件未提供可绑定的独立动作'}</div></div>`
      : rows.map((r, idx) => {
          const isMuted = !r.bound;
          return `
            <div class="hotkey-row ${idx === sel ? 'selected' : ''}" data-hrow="${idx}">
              <span class="hotkey-row-title">${escHtml(r.title)}</span>
              <span class="hotkey-badge ${isMuted ? 'muted' : ''}">${escHtml(r.badgeText)}</span>
            </div>
          `;
        }).join('');

    let cardHtml = `<div class="empty-state"><div class="empty-sub">请选择左侧条目</div></div>`;
    if (current) {
      if (current.isRecordable) {
        const scopeTitle = current.isLocal ? '当前快捷键（仅截图画布内生效）' : '当前快捷键（全局生效）';
        const tip = state.recording
          ? '按下新组合键后立即生效。按 Esc 取消；发生冲突时保留原设置。'
          : current.isLocal
            ? '仅在截图画布内处理，文字输入、贴图、长截图和录屏中不触发，不注册全局热键。'
            : '点击上方按键框或“修改快捷键”直接按键，支持 F1–F24 及组合键；冲突保留原设置。';
        cardHtml = `
          <div>
            <div class="hotkey-card-title">${escHtml(current.title)}</div>
            <div class="hotkey-card-scope">${escHtml(current.scopeDesc)}</div>
          </div>
          <div class="hotkey-divider"></div>
          <div class="hotkey-section-label">${scopeTitle}</div>
          <div class="keycap-box ${state.recording ? 'recording' : ''}" id="keycap-box" title="点击录制新快捷键">
            ${renderKeycaps(current.binding, state.recording)}
          </div>
          <div class="hotkey-tip">${escHtml(tip)}</div>
          <div class="hotkey-card-actions">
            <button type="button" class="btn btn-primary" id="btn-hk-record">
              ${state.recording ? '取消修改 (Esc)' : '修改快捷键'}
            </button>
            ${!state.recording ? `
              <div class="hotkey-card-subactions ${current.canClear ? '' : 'single'}">
                ${current.canClear ? '<button type="button" class="btn btn-sm" id="btn-hk-clear">清除</button>' : ''}
                <button type="button" class="btn btn-sm" id="btn-hk-reset">${svg('rotateCcw', 13, 1.85)} 恢复默认</button>
              </div>
            ` : ''}
          </div>
        `;
      } else {
        cardHtml = `
          <div>
            <div class="hotkey-card-title">${escHtml(current.title)}</div>
            <div class="hotkey-card-scope">${escHtml(current.scopeDesc)}</div>
          </div>
          <div class="hotkey-divider"></div>
          <div class="hotkey-tip">按 Enter 或点击下方按钮进入操作。</div>
          <div class="hotkey-card-actions">
            <button type="button" class="btn btn-primary" id="btn-hk-enter">${current.isPluginLink ? '管理此插件快捷键' : '应用此设置'}</button>
          </div>
        `;
      }
    }

    contentHtml = `
      <div class="prefs-header">
        <div class="prefs-title-group">
          ${isPlugin ? `<button type="button" class="btn btn-sm btn-ghost" id="btn-back-plugins">${svg('back', 14, 2)} 插件中心</button>` : ''}
          <h2 class="prefs-title">${escHtml(state.pageTitle || '快捷键设置')}</h2>
        </div>
      </div>
      <div class="hotkey-layout">
        <div class="hotkey-list" id="hotkey-list">${listHtml}</div>
        <div class="hotkey-card">${cardHtml}</div>
      </div>
    `;
  } else {
    // General Settings (page === 'menu')
    const itemsHtml = rows.map((r, idx) => `
      <div class="setting-card ${idx === sel ? 'selected' : ''} ${r.danger ? 'danger' : ''}" data-gidx="${idx}">
        <div class="setting-left">
          <div class="setting-icon">${svg(r.iconKind || 'settings', 17, 1.85)}</div>
          <div class="setting-text">
            <div class="setting-title">${escHtml(r.title)}</div>
            <div class="setting-sub">${escHtml(r.subtitle)}</div>
          </div>
        </div>
        ${r.hasToggle
          ? `<button type="button" class="toggle ${r.toggleOn ? 'on' : ''}" data-gidx="${idx}"></button>`
          : `<span class="btn btn-sm ${r.danger ? 'btn-danger' : ''}">${escHtml(r.badge || '执行')}</span>`
        }
      </div>
    `).join('');

    contentHtml = `
      <div class="prefs-header">
        <div class="prefs-title-group">
          <h2 class="prefs-title">通用设置与系统</h2>
        </div>
        <span class="grid-hint">点击切换或按 Enter 执行</span>
      </div>
      <div class="prefs-scroll">${itemsHtml}</div>
    `;
  }

  $body.innerHTML = `
    <div class="prefs-view">
      <aside class="prefs-sidebar">
        <div class="nav-group">
          <button type="button" class="nav-item ${activeTab === 'plugins' ? 'active' : ''}" data-nav="plugins">
            ${svg('plugins', 16, 1.85)} <span>插件中心</span>
          </button>
          <button type="button" class="nav-item ${activeTab === 'settings' ? 'active' : ''}" data-nav="settings">
            ${svg('keyboard', 16, 1.85)} <span>快捷键设置</span>
          </button>
          <button type="button" class="nav-item ${activeTab === 'general' ? 'active' : ''}" data-nav="menu">
            ${svg('settings', 16, 1.85)} <span>通用设置</span>
          </button>
        </div>
        <div class="nav-footer">
          <button type="button" class="nav-item" data-nav="home">
            ${svg('search', 16, 1.85)} <span>返回搜索</span>
          </button>
          <div class="version-tag">ptools v${escHtml(state.version)}</div>
        </div>
      </aside>
      <section class="prefs-content">${contentHtml}</section>
    </div>
  `;

  // Sidebar nav clicks
  $body.querySelectorAll('[data-nav]').forEach((el) => {
    el.addEventListener('click', () => {
      post({ type: 'navigate', page: el.dataset.nav });
      $input.focus();
    });
  });

  const storeList = $body.querySelector('.store-list');
  if (storeList) storeList.scrollTop = previousScroll;
  $body.querySelectorAll('[data-section]').forEach(el => el.onclick = () => {
    catalogTab = el.dataset.section; discoverIndex = 0; storeList.scrollTop = 0; render(); $input.focus();
  });
  const filter = document.getElementById('available-filter');
  if (filter) filter.onclick = () => { onlyAvailable = !onlyAvailable; discoverIndex = 0; render(); $input.focus(); };
  $body.querySelectorAll('[data-center]').forEach(el => el.onclick = () => {
    if (el.dataset.center === 'manage') catalogTab = 'installed';
    centerPost(el.dataset.center, el.dataset.id); $input.focus();
  });
  // Plugins interactions
  document.getElementById('btn-install-plugin')?.addEventListener('click', () => post({ type: 'installPlugin' }));
  $body.querySelectorAll('[data-pidx]').forEach((el) => {
    const idx = Number(el.dataset.pidx);
    el.addEventListener('click', (e) => {
      if (e.target.closest('button')) return;
      post({ type: 'select', index: idx });
      $input.focus();
    });
  });
  $body.querySelectorAll('[data-toggle-id]').forEach((el) => {
    el.addEventListener('click', (e) => {
      e.stopPropagation();
      post({ type: 'pluginToggleById', id: el.dataset.toggleId });
    });
  });
  $body.querySelectorAll('[data-hotkeys-id]').forEach((el) => {
    el.addEventListener('click', (e) => {
      e.stopPropagation();
      post({ type: 'openPlugin', id: el.dataset.hotkeysId });
      $input.focus();
    });
  });
  $body.querySelectorAll('[data-uninstall-id]').forEach((el) => {
    el.addEventListener('click', (e) => {
      e.stopPropagation();
      post({ type: 'pluginUninstallById', id: el.dataset.uninstallId });
    });
  });

  // Hotkeys interactions
  document.getElementById('btn-back-plugins')?.addEventListener('click', () => {
    post({ type: 'navigate', page: 'plugins' });
    $input.focus();
  });
  $body.querySelectorAll('[data-hrow]').forEach((el) => {
    const idx = Number(el.dataset.hrow);
    el.addEventListener('click', () => {
      post({ type: 'select', index: idx });
      $input.focus();
    });
    el.addEventListener('dblclick', () => {
      post({ type: 'selectAndExecute', index: idx });
      $input.focus();
    });
  });
  document.getElementById('keycap-box')?.addEventListener('click', () => {
    if (!state.recording) post({ type: 'execute' });
  });
  document.getElementById('btn-hk-record')?.addEventListener('click', () => {
    if (state.recording) post({ type: 'cancelRecord' });
    else post({ type: 'execute' });
  });
  document.getElementById('btn-hk-clear')?.addEventListener('click', () => post({ type: 'clearHotkey' }));
  document.getElementById('btn-hk-reset')?.addEventListener('click', () => post({ type: 'resetHotkey' }));
  document.getElementById('btn-hk-enter')?.addEventListener('click', () => post({ type: 'execute' }));

  // General settings interactions
  $body.querySelectorAll('.setting-card').forEach((el) => {
    const idx = Number(el.dataset.gidx);
    el.addEventListener('click', () => {
      post({ type: 'selectAndExecute', index: idx });
      $input.focus();
    });
  });
}

/* ================= EMBEDDED IMAGE HISTORY (below the search bar) ================= */
function renderHistory() {
  const h = state.history || { items: [], selectedIds: [], activeId: null, ocrText: '', status: '' };
  const items = h.items || [];
  const selected = new Set(h.selectedIds || []);
  const active = h.activeId || null;
  $body.classList.remove('hidden');

  const cardsHtml = items.length === 0
    ? `<div class="preview-empty" style="padding:36px 0;text-align:center;">${h.query ? '没有匹配的截图记录' : '暂无图片历史'}</div>`
    : items.map((item) => `
        <div class="history-card ${selected.has(item.id) ? 'selected' : ''}" data-hid="${escHtml(item.id)}">
          <div class="card-thumb">
            <img src="/history-image/thumb/${encodeURIComponent(item.id)}" alt="" loading="lazy" draggable="false" />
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

  const previewHtml = active
    ? `<img src="/history-image/preview/${encodeURIComponent(active)}" data-id="${escHtml(active)}" alt="预览" draggable="false" />`
    : `<div class="preview-empty">暂无图片记录</div>`;

  $body.innerHTML = `
    <div class="history-view">
      <div class="history-pane">
        <div class="pane-head">
          <span class="pane-title">最近捕获 <span class="count-chip">${h.totalCount ?? items.length} 项</span></span>
          <div class="pane-actions">
            <button type="button" class="btn btn-sm btn-danger" id="hist-remove" ${selected.size === 0 ? 'disabled' : ''}>${svg('trash', 12, 2)} 删除选中</button>
            <button type="button" class="btn btn-sm btn-danger" id="hist-clear" ${!(h.totalCount > 0) ? 'disabled' : ''}>${svg('clear', 12, 2)} 清空历史</button>
          </div>
        </div>
        <div class="gallery-list" id="hist-list">${cardsHtml}</div>
      </div>
      <div class="history-detail">
        <div class="preview-stage" id="hist-stage">${previewHtml}</div>
        <div class="ocr-card">
          <div class="ocr-head">
            <span class="ocr-title">${svg('copy', 13, 1.9)} 离线识别文本</span>
            <button type="button" class="btn btn-sm" id="hist-copy-ocr" ${h.canCopyOcr ? '' : 'disabled'}>复制文字</button>
          </div>
          <textarea class="ocr-text" readonly placeholder="选择图片后自动离线识别文字…">${escHtml(h.ocrText || '')}</textarea>
        </div>
        <div class="history-actions">
          <button type="button" class="btn btn-primary" id="hist-pin" ${active ? '' : 'disabled'}>${svg('pin', 13, 1.9)} 贴到桌面</button>
          <button type="button" class="btn" id="hist-replay" ${h.canReplay ? '' : 'disabled'}>${svg('history', 13, 1.9)} 回溯</button>
          <button type="button" class="btn" id="hist-copy" ${active ? '' : 'disabled'}>${svg('copy', 13, 1.9)} 复制原图</button>
          <button type="button" class="btn" id="hist-save" ${active ? '' : 'disabled'}>${svg('download', 13, 1.9)} 另存为…</button>
        </div>
      </div>
      <div class="footer-bar">
        <div class="footer-left">${items.length} / ${h.totalCount ?? items.length} 项 · Ctrl 多选 · 方向键切换</div>
        <div class="footer-right">${escHtml(h.status || '双击或 Enter 贴图 · Ctrl+C 复制图片 · Esc 返回')}</div>
      </div>
    </div>
  `;

  $body.querySelectorAll('.history-card').forEach((el) => {
    const id = el.dataset.hid;
    el.addEventListener('click', (e) => {
      if (e.ctrlKey) {
        const next = new Set(selected);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        const arr = Array.from(next);
        post({ type: 'imageHistorySelect', ids: arr, activeId: next.has(id) ? id : (arr[0] || null) });
      } else {
        post({ type: 'imageHistorySelect', ids: [id], activeId: id });
      }
    });
    el.addEventListener('dblclick', () => {
      post({ type: 'imageHistorySelect', ids: [id], activeId: id });
      post({ type: 'imageHistoryAction', op: 'pin' });
    });
  });
  document.getElementById('hist-pin')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'pin' }));
  document.getElementById('hist-replay')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'replay' }));
  document.getElementById('hist-copy')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'copyImage' }));
  document.getElementById('hist-save')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'saveImage' }));
  document.getElementById('hist-copy-ocr')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'copyOcr' }));
  document.getElementById('hist-remove')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'removeSelected' }));
  document.getElementById('hist-clear')?.addEventListener('click', () => post({ type: 'imageHistoryAction', op: 'clearAll' }));

  const activeEl = $body.querySelector('.history-card.selected');
  if (activeEl) activeEl.scrollIntoView({ block: 'nearest' });
}

function renderContextMenu(menu) {
  if (!menu || !menu.items || menu.items.length === 0) {
    closeContextMenu();
    return;
  }
  ctxState = menu;
  $ctx.innerHTML = menu.items
    .map((item) => `
      <button type="button" class="ctx-item ${item.danger ? 'danger' : ''}" data-op="${escHtml(item.op)}">
        <span class="ctx-left">${svg(item.icon, 14, 1.85)}<span>${escHtml(item.label)}</span></span>
        ${item.shortcut ? `<span class="ctx-key">${escHtml(item.shortcut)}</span>` : ''}
      </button>
    `)
    .join('');
  $ctx.classList.remove('hidden');
  const rect = $ctx.getBoundingClientRect();
  const x = Math.min(menu.x, window.innerWidth - rect.width - 8);
  const y = Math.min(menu.y, window.innerHeight - rect.height - 8);
  $ctx.style.left = `${Math.max(8, x)}px`;
  $ctx.style.top = `${Math.max(8, y)}px`;

  $ctx.querySelectorAll('.ctx-item').forEach((el) => {
    el.addEventListener('click', () => {
      const op = el.dataset.op;
      closeContextMenu();
      post({ type: 'appAction', op });
    });
  });
}

function render() {
  if (!state) return;
  const isHistory = state.page === 'history';
  const isPrefs = !isHistory && state.page !== 'home';
  const isExpanded = isPrefs || isHistory || state.mode !== 'search' || (state.rows && state.rows.length > 0) || Boolean(state.query.trim());

  $app.classList.toggle('expanded', isExpanded);
  $app.classList.toggle('prefs-mode', isPrefs);
  $app.classList.toggle('history-mode', isHistory);
  $brandBtn.classList.toggle('active', isPrefs);

  if ($input.placeholder !== state.placeholder) {
    $input.placeholder = state.placeholder;
  }
  if (!composing && $input.value !== state.query) {
    $input.value = state.query;
  }

  renderLeading();

  if (state.page === 'history') {
    renderHistory();
  } else if (isPrefs) {
    renderPreferences();
  } else if (state.mode === 'calculator') {
    renderCalculator();
  } else if (state.mode === 'terminal') {
    renderTerminal();
  } else {
    renderGrid();
  }
}

window.__ptoolsReceive = (payload) => {
  if (payload.kind === 'state') {
    if (payload.page !== 'plugins' && payload.page !== 'plugin') {catalogTab = 'installed'; onlyAvailable = false;}
    const revealPlugin = payload.page === 'plugins' && catalogTab === 'installed' && payload.selected !== state?.selected;
    if (payload.query !== state?.query) discoverIndex = 0;
    state = payload;
    hoverIndex = null;
    render();
    if (revealPlugin) $body.querySelector('[data-pidx].selected')?.scrollIntoView({block:'nearest'});
  } else if (payload.kind === 'focus') {
    $input.focus();
    if (payload.selectAll) $input.select();
  } else if (payload.kind === 'contextMenu') {
    renderContextMenu(payload);
  }
};

// Signal Rust host that the WebView JS runtime is ready for initial state.
post({ type: 'ready' });
