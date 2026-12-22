'use client';

import Link from 'next/link';
import {
  CloudSlash,
  ArrowsClockwise,
  Phone,
  House,
} from '@phosphor-icons/react';

export interface ServiceUnavailableProps {
  onRetry?: () => void;
  phone?: string | null;
  restaurantName?: string;
  title?: string;
  message?: string;
  isRetrying?: boolean;
}

export function ServiceUnavailable({
  onRetry,
  phone,
  restaurantName,
  title = 'Service Temporarily Unreachable',
  message = 'We could not reach the restaurant menu server right now. It may be waking up or experiencing a temporary network issue.',
  isRetrying = false,
}: ServiceUnavailableProps) {
  const sanitizedPhone = phone ? phone.replace(/[^\d+]/g, '') : '';

  const handleRetry = () => {
    if (onRetry) {
      onRetry();
    } else if (typeof window !== 'undefined') {
      window.location.reload();
    }
  };

  return (
    <main className="min-h-dvh safe-top safe-bottom flex flex-col items-center justify-center p-4 sm:p-6 bg-[#f8f6f2] dark:bg-[#0c0e12] text-neutral-900 dark:text-neutral-100 font-sans transition-colors duration-200">
      <div className="w-full max-w-sm sm:max-w-md bg-white/90 dark:bg-neutral-900/90 backdrop-blur-xl rounded-3xl border border-neutral-200/80 dark:border-neutral-800 p-7 sm:p-9 text-center shadow-2xl animate-scale-spring space-y-6">
        <div className="w-16 h-16 rounded-2xl bg-amber-50 dark:bg-amber-950/60 text-amber-600 dark:text-amber-400 flex items-center justify-center mx-auto border border-amber-200/60 dark:border-amber-800/60 shadow-xs">
          <CloudSlash size={32} weight="bold" />
        </div>

        <div className="space-y-2">
          <span className="text-[10px] font-black uppercase tracking-widest text-amber-700 dark:text-amber-400 bg-amber-100/70 dark:bg-amber-950/80 px-2.5 py-0.5 rounded-full inline-block">
            503 · Service Unavailable
          </span>
          <h1 className="text-xl sm:text-2xl font-black font-display tracking-tight text-neutral-900 dark:text-white">
            {title}
          </h1>
          <p className="text-xs sm:text-sm text-neutral-500 dark:text-neutral-400 leading-relaxed max-w-xs mx-auto">
            {message}
          </p>
        </div>

        <div className="pt-2 flex flex-col gap-2.5">
          <button
            type="button"
            onClick={handleRetry}
            disabled={isRetrying}
            className="touch-tactile w-full inline-flex items-center justify-center gap-2 bg-orange-500 hover:bg-orange-600 disabled:opacity-60 active:scale-95 text-white font-bold text-xs sm:text-sm py-3 px-5 rounded-2xl transition-all shadow-md cursor-pointer"
          >
            <ArrowsClockwise
              size={16}
              weight="bold"
              className={isRetrying ? 'animate-spin' : ''}
            />
            <span>{isRetrying ? 'Reconnecting...' : 'Retry Connection'}</span>
          </button>

          {sanitizedPhone && (
            <a
              href={`tel:${sanitizedPhone}`}
              className="touch-tactile w-full inline-flex items-center justify-center gap-2 bg-emerald-600 hover:bg-emerald-700 active:scale-95 text-white font-bold text-xs sm:text-sm py-3 px-5 rounded-2xl transition-all shadow-md"
            >
              <Phone size={16} weight="bold" />
              <span>Call {restaurantName || 'Restaurant'} ({phone})</span>
            </a>
          )}

          <Link
            href="/"
            className="touch-tactile w-full inline-flex items-center justify-center gap-2 bg-neutral-100 dark:bg-neutral-800 hover:bg-neutral-200 dark:hover:bg-neutral-700 text-neutral-800 dark:text-neutral-200 font-bold text-xs sm:text-sm py-3 px-5 rounded-2xl transition-all border border-neutral-300 dark:border-neutral-700"
          >
            <House size={16} weight="bold" />
            <span>Return Home</span>
          </Link>
        </div>

        {restaurantName && (
          <div className="pt-4 border-t border-neutral-100 dark:border-neutral-800/80 text-[11px] text-neutral-400 font-medium">
            {restaurantName} · Direct Dining Service
          </div>
        )}
      </div>
    </main>
  );
}
