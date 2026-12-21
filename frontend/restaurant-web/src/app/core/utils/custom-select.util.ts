/**
 * Global Apple-inspired custom dropdown menu portal for all native `<select>` elements.
 * Preserves native Angular `[(ngModel)]`, `(change)`, `[disabled]`, and keyboard semantics
 * while replacing the OS popup with a themed floating menu.
 */
let initialized = false;

export function initGlobalCustomSelects(): void {
  if (initialized || typeof document === 'undefined') return;
  initialized = true;

  let activeSelect: HTMLSelectElement | null = null;
  let activeIndex = -1;
  let menuEl: HTMLDivElement | null = null;

  const ensureMenu = (): HTMLDivElement => {
    if (menuEl) return menuEl;
    menuEl = document.createElement('div');
    menuEl.className = 'custom-select-menu';
    menuEl.setAttribute('role', 'listbox');
    menuEl.tabIndex = -1;
    document.body.appendChild(menuEl);
    return menuEl;
  };

  const closeMenu = (restoreFocus = false) => {
    if (!activeSelect || !menuEl) return;
    const prev = activeSelect;
    prev.removeAttribute('aria-expanded');
    activeSelect = null;
    activeIndex = -1;
    menuEl.classList.remove('is-open');
    menuEl.style.display = 'none';
    if (restoreFocus) prev.focus({ preventScroll: true });
  };

  const getEnabledIndices = (select: HTMLSelectElement): number[] =>
    Array.from(select.options)
      .map((opt, idx) => (opt.disabled ? -1 : idx))
      .filter((idx) => idx !== -1);

  const highlightOption = (idx: number) => {
    if (!menuEl) return;
    activeIndex = idx;
    const items = menuEl.querySelectorAll<HTMLButtonElement>('.custom-select-option');
    items.forEach((btn) => {
      const optIdx = Number(btn.dataset['index']);
      const isActive = optIdx === idx;
      btn.classList.toggle('is-highlighted', isActive);
      if (isActive) btn.scrollIntoView({ block: 'nearest' });
    });
  };

  const selectOption = (idx: number) => {
    if (!activeSelect) return;
    const opt = activeSelect.options[idx];
    if (!opt || opt.disabled) return;
    const target = activeSelect;
    const changed = target.value !== opt.value;
    target.value = opt.value;
    closeMenu(true);
    if (changed) {
      target.dispatchEvent(new Event('input', { bubbles: true }));
      target.dispatchEvent(new Event('change', { bubbles: true }));
    }
  };

  const positionMenu = (select: HTMLSelectElement, menu: HTMLDivElement) => {
    const rect = select.getBoundingClientRect();
    const minWidth = Math.max(rect.width, 168);
    const maxWidth = Math.min(window.innerWidth - 16, Math.max(minWidth, 320));
    menu.style.minWidth = `${minWidth}px`;
    menu.style.maxWidth = `${maxWidth}px`;

    const menuHeight = Math.min(menu.scrollHeight || 240, 264);
    const spaceBelow = window.innerHeight - rect.bottom - 8;
    const spaceAbove = rect.top - 8;
    const openAbove = spaceBelow < Math.min(menuHeight, 180) && spaceAbove > spaceBelow;

    const top = openAbove ? Math.max(8, rect.top - menuHeight - 6) : rect.bottom + 6;
    const left = Math.min(Math.max(8, rect.left), window.innerWidth - minWidth - 8);

    menu.style.top = `${top}px`;
    menu.style.left = `${left}px`;
    menu.classList.toggle('open-above', openAbove);
  };

  const openMenu = (select: HTMLSelectElement) => {
    if (select.disabled || select.multiple || select.hasAttribute('data-native-select')) return;
    if (activeSelect === select) {
      closeMenu(false);
      return;
    }

    const menu = ensureMenu();
    menu.innerHTML = '';

    const options = Array.from(select.options);
    if (options.length === 0) return;

    let currentGroup: Element | null = null;
    options.forEach((opt, idx) => {
      const parent = opt.parentElement;
      if (parent && parent.tagName === 'OPTGROUP' && parent !== currentGroup) {
        currentGroup = parent;
        const label = parent.getAttribute('label');
        if (label) {
          const groupEl = document.createElement('div');
          groupEl.className = 'custom-select-group';
          groupEl.textContent = label;
          menu.appendChild(groupEl);
        }
      }

      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'custom-select-option';
      btn.setAttribute('role', 'option');
      btn.dataset['index'] = String(idx);
      btn.disabled = opt.disabled;

      const isSelected = opt.value === select.value && idx === select.selectedIndex;
      if (isSelected) {
        btn.classList.add('is-selected');
        btn.setAttribute('aria-selected', 'true');
        activeIndex = idx;
      }

      const textSpan = document.createElement('span');
      textSpan.className = 'custom-select-label';
      textSpan.textContent = opt.textContent?.trim() || opt.label || '';
      btn.appendChild(textSpan);

      if (isSelected) {
        const check = document.createElement('i');
        check.className = 'ph-bold ph-check custom-select-check';
        btn.appendChild(check);
      }

      btn.addEventListener('mousedown', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        selectOption(idx);
      });

      menu.appendChild(btn);
    });

    activeSelect = select;
    select.setAttribute('aria-expanded', 'true');
    menu.classList.toggle('is-dark', Boolean(select.closest('.theme-dark, [data-theme="dark"]')));
    menu.style.display = 'flex';
    positionMenu(select, menu);

    requestAnimationFrame(() => {
      menu.classList.add('is-open');
      if (activeIndex >= 0) highlightOption(activeIndex);
    });
  };

  document.addEventListener(
    'mousedown',
    (e) => {
      const target = e.target as HTMLElement | null;
      if (!target) return;

      if (menuEl && menuEl.contains(target)) return;

      const select = target.closest('select') as HTMLSelectElement | null;
      if (
        select &&
        !select.disabled &&
        !select.multiple &&
        !select.hasAttribute('data-native-select')
      ) {
        if (e.button === 0) {
          e.preventDefault();
          select.focus({ preventScroll: true });
          openMenu(select);
        }
        return;
      }

      if (activeSelect) closeMenu(false);
    },
    true,
  );

  document.addEventListener(
    'keydown',
    (e) => {
      const select = (e.target as HTMLElement | null)?.closest(
        'select',
      ) as HTMLSelectElement | null;
      if (!activeSelect && select && !select.disabled && !select.multiple) {
        if (e.key === ' ' || e.key === 'Enter' || e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault();
          openMenu(select);
        }
        return;
      }

      if (!activeSelect) return;

      const enabled = getEnabledIndices(activeSelect);
      if (e.key === 'Escape' || e.key === 'Tab') {
        e.preventDefault();
        closeMenu(e.key === 'Escape');
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const pos = enabled.indexOf(activeIndex);
        const next = enabled[(pos + 1) % enabled.length];
        if (next !== undefined) highlightOption(next);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const pos = enabled.indexOf(activeIndex);
        const prev = enabled[(pos - 1 + enabled.length) % enabled.length];
        if (prev !== undefined) highlightOption(prev);
      } else if (e.key === 'Home' && enabled.length > 0) {
        e.preventDefault();
        highlightOption(enabled[0]);
      } else if (e.key === 'End' && enabled.length > 0) {
        e.preventDefault();
        highlightOption(enabled[enabled.length - 1]);
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        if (activeIndex >= 0) selectOption(activeIndex);
      }
    },
    true,
  );

  window.addEventListener(
    'scroll',
    (e) => {
      if (activeSelect && menuEl && !menuEl.contains(e.target as Node)) {
        closeMenu(false);
      }
    },
    true,
  );

  window.addEventListener('resize', () => {
    if (activeSelect) closeMenu(false);
  });
}
