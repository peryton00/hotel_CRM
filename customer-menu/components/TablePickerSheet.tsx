'use client';

import { useState, useEffect, useMemo } from 'react';
import { useRouter } from 'next/navigation';
import {
  Armchair,
  ArrowRight,
  MagnifyingGlass,
  Users,
  X,
  ArrowClockwise,
} from '@phosphor-icons/react';
import { getPublicTables } from '@/lib/api';

interface PublicTableItem {
  id?: string;
  number: string;
  table_number?: string;
  section?: string;
  capacity?: number;
  status?: string;
  ordering_enabled?: boolean;
  qr_token?: string;
  token?: string;
}

interface TablePickerSheetProps {
  isOpen: boolean;
  onClose: () => void;
}

const normalizeTableLabel = (label: string) => {
  const digits = /^(?:t(?:bl)?[- ]?)?0*(\d+)$/i.exec(label.trim());
  return digits ? digits[1] : label.trim().toLowerCase();
};

const resolveTableToken = (table: PublicTableItem) => {
  const rawToken = table.qr_token || table.token;
  if (rawToken) return rawToken;
  const label = table.number || table.table_number || '';
  const normalized = normalizeTableLabel(label);
  return /^\d+$/.test(normalized) ? 'tbl-' + normalized.padStart(2, '0') : label;
};

export function TablePickerSheet({ isOpen, onClose }: TablePickerSheetProps) {
  const router = useRouter();
  const [tables, setTables] = useState<PublicTableItem[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [loadError, setLoadError] = useState('');
  const [searchInput, setSearchInput] = useState('');
  const [lookupError, setLookupError] = useState('');

  const fetchTables = async () => {
    setIsLoading(true);
    setLoadError('');
    try {
      const { data } = await getPublicTables();
      setTables(Array.isArray(data) ? data : []);
    } catch {
      setLoadError('Unable to load the table list. Please try again.');
    } finally {
      setIsLoading(false);
    }
  };

  useEffect(() => {
    if (!isOpen) return;
    setLookupError('');
    fetchTables();
  }, [isOpen]);

  const filteredTables = useMemo(() => {
    const q = searchInput.trim().toLowerCase();
    if (!q) return tables;
    const normQ = normalizeTableLabel(searchInput);
    return tables.filter((t) => {
      const num = (t.number || t.table_number || '').toLowerCase();
      const sec = (t.section || '').toLowerCase();
      return (
        num.includes(q) ||
        sec.includes(q) ||
        normalizeTableLabel(t.number || t.table_number || '') === normQ
      );
    });
  }, [tables, searchInput]);

  const navigateToTable = (table: PublicTableItem) => {
    const token = resolveTableToken(table);
    onClose();
    router.push(`/table/${encodeURIComponent(token)}`);
  };

  const handleManualSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const input = searchInput.trim();
    if (!input) return;

    let currentTables = tables;
    if (currentTables.length === 0 && !isLoading) {
      try {
        const { data } = await getPublicTables();
        currentTables = Array.isArray(data) ? data : [];
        setTables(currentTables);
      } catch {
        setLookupError('Unable to load the table list. Please try again.');
        return;
      }
    }

    if (currentTables.length === 0) {
      setLookupError('The restaurant has not published its tables yet. Please ask staff for the menu.');
      return;
    }

    const normInput = normalizeTableLabel(input);
    const matches = currentTables.filter((t) =>
      [t.number, t.table_number].some((label) => label && normalizeTableLabel(label) === normInput),
    );
    const matched =
      matches.find((t) => t.number === input || t.table_number === input) ??
      (matches.length === 1 ? matches[0] : undefined);

    if (!matched) {
      setLookupError('Could not find that table. Check the number or scan its QR code.');
      return;
    }

    navigateToTable(matched);
  };

  if (!isOpen) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-end sm:items-center justify-center p-0 sm:p-4 bg-neutral-950/60 backdrop-blur-xs animate-fade-in"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full sm:max-w-lg bg-white dark:bg-neutral-900 rounded-t-3xl sm:rounded-3xl border-t sm:border border-neutral-200 dark:border-neutral-800 shadow-2xl max-h-[90dvh] flex flex-col overflow-hidden animate-slide-up-spring pb-[env(safe-area-inset-bottom)]">
        {/* Mobile drag indicator */}
        <div className="sm:hidden flex justify-center pt-2.5 pb-1 shrink-0">
          <div className="w-10 h-1 rounded-full bg-neutral-300 dark:bg-neutral-700" />
        </div>

        {/* Sticky Sheet Header */}
        <div className="px-5 pt-3 pb-3 border-b border-neutral-100 dark:border-neutral-800 flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-xl bg-orange-50 dark:bg-orange-950/50 text-orange-600 dark:text-orange-400 flex items-center justify-center shrink-0">
              <Armchair size={20} weight="bold" />
            </div>
            <div className="min-w-0">
              <h2 className="font-black text-base text-neutral-900 dark:text-white truncate">
                Select Your Table
              </h2>
              <p className="text-[11px] text-neutral-500 dark:text-neutral-400 truncate">
                Tap your table or enter the number on your standee
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close table picker"
            className="text-neutral-400 hover:text-neutral-600 dark:hover:text-neutral-200 p-2 rounded-xl cursor-pointer shrink-0"
          >
            <X size={18} weight="bold" />
          </button>
        </div>

        {/* Manual Search / Quick Entry Bar */}
        <form onSubmit={handleManualSubmit} className="px-5 pt-4 pb-3 space-y-2 shrink-0">
          <div className="flex gap-2">
            <div className="relative flex-1 min-w-0">
              <MagnifyingGlass
                size={16}
                weight="bold"
                className="absolute left-3.5 top-1/2 -translate-y-1/2 text-neutral-400 pointer-events-none"
              />
              <input
                type="text"
                placeholder="Search or enter table (e.g. 1, T-01)"
                value={searchInput}
                onChange={(e) => {
                  setSearchInput(e.target.value);
                  setLookupError('');
                }}
                className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-2xl pl-9 pr-3.5 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-white placeholder:text-neutral-400 focus:outline-none focus:ring-2 focus:ring-orange-500/25 font-medium"
              />
            </div>
            <button
              type="submit"
              disabled={!searchInput.trim() || isLoading}
              className="touch-tactile bg-orange-500 hover:bg-orange-600 active:scale-95 disabled:opacity-40 text-white font-bold text-xs px-4 py-2.5 rounded-2xl transition-all shadow-xs flex items-center gap-1.5 cursor-pointer shrink-0"
            >
              <span>Go</span>
              <ArrowRight size={14} weight="bold" />
            </button>
          </div>

          {lookupError && (
            <p
              role="alert"
              className="text-xs font-medium text-rose-600 dark:text-rose-400 px-1"
            >
              {lookupError}
            </p>
          )}
        </form>

        {/* Scrollable Visual Table Grid */}
        <div className="flex-1 overflow-y-auto px-5 pb-5">
          {isLoading ? (
            <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
              {[1, 2, 3, 4, 5, 6].map((i) => (
                <div
                  key={i}
                  className="h-24 rounded-2xl bg-neutral-100 dark:bg-neutral-800 animate-pulse"
                />
              ))}
            </div>
          ) : loadError ? (
            <div className="py-8 text-center space-y-3">
              <p className="text-xs text-neutral-500 dark:text-neutral-400">{loadError}</p>
              <button
                type="button"
                onClick={fetchTables}
                className="touch-tactile inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-neutral-900 dark:bg-neutral-800 text-white text-xs font-bold cursor-pointer"
              >
                <ArrowClockwise size={14} weight="bold" />
                <span>Retry</span>
              </button>
            </div>
          ) : filteredTables.length === 0 ? (
            <div className="py-8 text-center space-y-1.5">
              <p className="text-xs font-bold text-neutral-700 dark:text-neutral-300">
                {tables.length === 0 ? 'No tables published yet' : 'No matching tables'}
              </p>
              <p className="text-[11px] text-neutral-500 dark:text-neutral-400">
                {tables.length === 0
                  ? 'Please ask staff for assistance.'
                  : 'Try clearing the search or enter your table number directly.'}
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
              {filteredTables.map((table, idx) => {
                const label = table.number || table.table_number || `${idx + 1}`;
                const isOccupied = String(table.status || '').toUpperCase() === 'OCCUPIED';
                return (
                  <button
                    key={table.id || label || idx}
                    type="button"
                    onClick={() => navigateToTable(table)}
                    className={`touch-tactile min-w-0 text-left p-3 rounded-2xl border transition-all active:scale-95 cursor-pointer flex flex-col justify-between gap-2 ${
                      isOccupied
                        ? 'bg-amber-50/50 dark:bg-amber-950/20 border-amber-200/80 dark:border-amber-800/50 hover:border-amber-400'
                        : 'bg-neutral-50 dark:bg-neutral-800/70 border-neutral-200/80 dark:border-neutral-700/80 hover:border-orange-400 dark:hover:border-orange-500'
                    }`}
                  >
                    <div className="flex items-start justify-between gap-1.5 min-w-0">
                      <span className="font-black text-sm text-neutral-900 dark:text-white truncate">
                        Table {label}
                      </span>
                      <span
                        className={`shrink-0 text-[9px] font-black uppercase tracking-wider px-1.5 py-0.5 rounded-full ${
                          isOccupied
                            ? 'bg-amber-100 dark:bg-amber-900/60 text-amber-800 dark:text-amber-300'
                            : 'bg-emerald-100 dark:bg-emerald-900/60 text-emerald-800 dark:text-emerald-300'
                        }`}
                      >
                        {isOccupied ? 'OCCUPIED' : 'AVAILABLE'}
                      </span>
                    </div>

                    <div className="flex items-center justify-between gap-1.5 text-[11px] text-neutral-500 dark:text-neutral-400 min-w-0">
                      <span className="truncate">{table.section || 'Main Dining'}</span>
                      {typeof table.capacity === 'number' && table.capacity > 0 && (
                        <span className="shrink-0 inline-flex items-center gap-0.5 font-semibold tabular-nums">
                          <Users size={11} weight="bold" />
                          {table.capacity}
                        </span>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
