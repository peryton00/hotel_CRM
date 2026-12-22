'use client';

import { useEffect, useState } from 'react';
import { ArrowsClockwise, CircleNotch } from '@phosphor-icons/react';

export interface DelayLoaderProps {
  variant?: 'home' | 'menu' | 'minimal';
  onRetry?: () => void;
  title?: string;
  className?: string;
}

export function DelayLoader({
  variant = 'menu',
  onRetry,
  title,
  className = '',
}: DelayLoaderProps) {
  const [elapsedSeconds, setElapsedSeconds] = useState(0);

  useEffect(() => {
    const timer = window.setInterval(() => {
      setElapsedSeconds((prev) => prev + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, []);

  const showConnecting = elapsedSeconds >= 3 && elapsedSeconds <= 10;
  const showWaking = elapsedSeconds > 10;

  return (
    <div
      className={`min-h-dvh bg-[#f8f6f2] dark:bg-[#0c0e12] text-neutral-900 dark:text-neutral-100 safe-top safe-bottom ${className}`}
      role="status"
      aria-live="polite"
      aria-busy="true"
    >
      {/* Top sticky header skeleton */}
      <div className="sticky top-0 z-20 border-b border-neutral-200/70 dark:border-neutral-800/80 bg-[#f8f6f2]/90 dark:bg-[#0c0e12]/90 backdrop-blur-md">
        <div className="max-w-5xl mx-auto px-4 py-3.5 flex items-center justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-9 h-9 rounded-xl bg-neutral-200/80 dark:bg-neutral-800 animate-pulse shrink-0" />
            <div className="space-y-1.5 min-w-0">
              <div className="h-4 w-32 sm:w-44 rounded-lg bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
              <div className="h-2.5 w-20 rounded-md bg-neutral-200/60 dark:bg-neutral-800/70 animate-pulse" />
            </div>
          </div>
          <div className="h-8 w-20 rounded-full bg-neutral-200/80 dark:bg-neutral-800 animate-pulse shrink-0" />
        </div>
      </div>

      <div className="max-w-5xl mx-auto px-4 py-5 space-y-5">
        {/* Elapsed-time status banner after 3s */}
        {(showConnecting || showWaking || title) && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-neutral-200/80 dark:border-neutral-800 bg-white/85 dark:bg-neutral-900/85 px-4 py-3 shadow-xs animate-fade-in">
            <div className="flex items-center gap-2.5 min-w-0">
              <CircleNotch
                size={18}
                weight="bold"
                className="text-orange-500 animate-spin shrink-0"
              />
              <span className="text-xs sm:text-sm font-semibold text-neutral-700 dark:text-neutral-200 tabular-nums truncate">
                {showWaking
                  ? `Waking up cloud server... (${elapsedSeconds}s)`
                  : showConnecting
                    ? `Connecting to restaurant... (${elapsedSeconds}s)`
                    : title}
              </span>
            </div>

            {showWaking && onRetry && (
              <button
                type="button"
                onClick={onRetry}
                className="touch-tactile inline-flex items-center gap-1.5 rounded-xl bg-orange-500 hover:bg-orange-600 text-white text-xs font-bold px-3.5 py-2 shadow-xs cursor-pointer shrink-0"
              >
                <ArrowsClockwise size={14} weight="bold" />
                <span>Retry</span>
              </button>
            )}
          </div>
        )}

        {variant === 'home' && (
          <div className="rounded-3xl border border-neutral-200/70 dark:border-neutral-800/80 bg-white/75 dark:bg-neutral-900/75 p-5 sm:p-7 space-y-4">
            <div className="h-3 w-24 rounded-full bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
            <div className="h-7 w-3/4 max-w-sm rounded-xl bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
            <div className="h-4 w-full max-w-md rounded-lg bg-neutral-200/60 dark:bg-neutral-800/70 animate-pulse" />
            <div className="flex gap-2.5 pt-1">
              <div className="h-10 w-32 rounded-2xl bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
              <div className="h-10 w-28 rounded-2xl bg-neutral-200/60 dark:bg-neutral-800/70 animate-pulse" />
            </div>
          </div>
        )}

        {variant !== 'minimal' && (
          <>
            {/* Search + Category Pills Skeleton */}
            <div className="space-y-3">
              <div className="h-11 w-full rounded-2xl bg-white/80 dark:bg-neutral-900/80 border border-neutral-200/70 dark:border-neutral-800/80 animate-pulse" />
              <div className="flex gap-2 overflow-hidden">
                {[72, 88, 64, 96, 80].map((w, idx) => (
                  <div
                    key={idx}
                    style={{ width: w }}
                    className="h-8 rounded-full bg-neutral-200/80 dark:bg-neutral-800 animate-pulse shrink-0"
                  />
                ))}
              </div>
            </div>

            {/* Dish Cards Skeleton Grid */}
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3.5">
              {Array.from({ length: 6 }).map((_, idx) => (
                <div
                  key={idx}
                  className="rounded-2xl border border-neutral-200/70 dark:border-neutral-800/80 bg-white/85 dark:bg-neutral-900/85 p-3.5 flex gap-3.5 items-center"
                >
                  <div className="w-20 h-20 rounded-xl bg-neutral-200/80 dark:bg-neutral-800 animate-pulse shrink-0" />
                  <div className="flex-1 min-w-0 space-y-2">
                    <div className="h-4 w-3/4 rounded-md bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
                    <div className="h-3 w-full rounded-md bg-neutral-200/60 dark:bg-neutral-800/70 animate-pulse" />
                    <div className="flex items-center justify-between pt-1">
                      <div className="h-4 w-14 rounded-md bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
                      <div className="h-7 w-16 rounded-xl bg-neutral-200/80 dark:bg-neutral-800 animate-pulse" />
                    </div>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
