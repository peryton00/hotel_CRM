'use client';

import { useState, useEffect, useMemo, useRef, useCallback } from 'react';
import {
  Armchair,
  ArrowRight,
  ArrowUpRight,
  CalendarCheck,
  Star,
  ChatCircleDots,
  Phone,
  Clock,
  Sparkle,
  Plant,
  Flame,
  X,
  GoogleLogo,
  CheckCircle,
  ForkKnife,
  User,
  CaretRight,
  Gift,
  MagnifyingGlass,
  BowlFood,
} from '@phosphor-icons/react';
import { dynaura } from 'dynaura';
import {
  getMenu,
  getRestaurantInfo,
  subscribeRestaurantStatus,
  createReservation,
  createFeedback,
  getPublicFeedback,
} from '@/lib/api';
import type {
  MenuCategory,
  MenuItem,
  RestaurantInfo,
  PublicReview,
} from '@/lib/types';
import { ThemeToggle } from '@/components/ThemeToggle';
import { CustomerAccountDrawer, AccountButton } from '@/components/CustomerAccountDrawer';
import { TablePickerSheet } from '@/components/TablePickerSheet';
import { DelayLoader } from '@/components/DelayLoader';
import { ServiceUnavailable } from '@/components/ServiceUnavailable';

// Helper to get local date string YYYY-MM-DD
const getTodayDateString = () => {
  const d = new Date();
  const year = d.getFullYear();
  const month = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${year}-${month}-${day}`;
};

// Helper to get local time string HH:MM
const getCurrentTimeString = () => {
  const d = new Date();
  const hours = String(d.getHours()).padStart(2, '0');
  const minutes = String(d.getMinutes()).padStart(2, '0');
  return `${hours}:${minutes}`;
};

// Helper for smart default reservation time (30 mins ahead)
const getDefaultReserveTime = () => {
  const d = new Date();
  d.setMinutes(d.getMinutes() + 30);
  const hours = String(d.getHours()).padStart(2, '0');
  const minutes = String(d.getMinutes()).padStart(2, '0');
  return `${hours}:${minutes}`;
};

export default function CustomerFrontHomeScreen() {
  // Dynamic database states
  const [restaurant, setRestaurant] = useState<RestaurantInfo | null>(null);
  const [publicReviews, setPublicReviews] = useState<PublicReview[]>([]);
  const [chefSpecials, setChefSpecials] = useState<MenuItem[]>([]);
  const [menuCategories, setMenuCategories] = useState<MenuCategory[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [activeView, setActiveView] = useState<'home' | 'account'>('home');

  // Bottom sheets / modals
  const [isTableSheetOpen, setIsTableSheetOpen] = useState(false);
  const [isReserveSheetOpen, setIsReserveSheetOpen] = useState(false);
  const [isFeedbackSheetOpen, setIsFeedbackSheetOpen] = useState(false);
  const [isMenuModalOpen, setIsMenuModalOpen] = useState(false);
  const [menuSearch, setMenuSearch] = useState('');
  const [menuDietFilter, setMenuDietFilter] = useState<'all' | 'veg' | 'non-veg'>('all');

  // Reservation form
  const [reserveName, setReserveName] = useState('');
  const [reservePhone, setReservePhone] = useState('');
  const [reserveGuests, setReserveGuests] = useState(2);
  const [reserveDate, setReserveDate] = useState(getTodayDateString);
  const [reserveTime, setReserveTime] = useState(getDefaultReserveTime);
  const [reserveNotes, setReserveNotes] = useState('');
  const [reserveHoneypot, setReserveHoneypot] = useState('');
  const [isSubmittingReservation, setIsSubmittingReservation] = useState(false);
  const isSubmittingReservationRef = useRef(false);



  // Feedback form
  const [feedbackRating, setFeedbackRating] = useState(5);
  const [feedbackComment, setFeedbackComment] = useState('');
  const [feedbackName, setFeedbackName] = useState('');
  const [feedbackPhone, setFeedbackPhone] = useState('');
  const [feedbackHoneypot, setFeedbackHoneypot] = useState('');
  const [feedbackSubmitted, setFeedbackSubmitted] = useState(false);
  const [isSubmittingFeedback, setIsSubmittingFeedback] = useState(false);
  const isSubmittingFeedbackRef = useRef(false);

  useEffect(() => {
    if (!isFeedbackSheetOpen) return;
    setFeedbackName(localStorage.getItem('customer_name') || '');
    setFeedbackPhone(localStorage.getItem('customer_phone') || '');
  }, [isFeedbackSheetOpen]);

  useEffect(() => {
    const open = () => {
      setFeedbackSubmitted(false);
      setIsFeedbackSheetOpen(true);
    };
    if (new URLSearchParams(window.location.search).has('feedback')) open();
    window.addEventListener('settlement-feedback', open);
    return () => window.removeEventListener('settlement-feedback', open);
  }, []);

  // Fetch all data dynamically from the database
  const loadDatabaseData = useCallback(async () => {
    setIsLoading(true);
    try {
      const [restRes, menuRes, feedbackRes] = await Promise.allSettled([
        getRestaurantInfo(),
        getMenu(),
        getPublicFeedback(),
      ]);

      if (restRes.status === 'fulfilled' && restRes.value?.data) {
        setRestaurant(restRes.value.data);
      }

      if (menuRes.status === 'fulfilled' && menuRes.value?.data?.items?.length) {
        const items: MenuItem[] = menuRes.value.data.items;
        const available = items.filter((i) => i.is_available);
        setChefSpecials(available);
        if (Array.isArray(menuRes.value.data.categories)) {
          setMenuCategories(
            (menuRes.value.data.categories as MenuCategory[])
              .filter((c) => c.is_active)
              .sort((a, b) => a.display_order - b.display_order),
          );
        }
      }

      if (feedbackRes.status === 'fulfilled' && Array.isArray(feedbackRes.value?.data)) {
        setPublicReviews(feedbackRes.value.data);
      }
    } catch (err) {
      console.error('Error loading restaurant data:', err);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    loadDatabaseData();
  }, [loadDatabaseData]);

  useEffect(() => {
    return subscribeRestaurantStatus((status) => {
      setRestaurant((prev) =>
        prev
          ? { ...prev, restaurant_status: status.restaurant_status }
          : prev,
      );
    });
  }, []);

  const handleReservationSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isSubmittingReservationRef.current || isSubmittingReservation) return;
    if (reserveHoneypot) return; // PentAGI anti-bot honeypot

    const cleanPhone = reservePhone.replace(/\D/g, '');
    if (cleanPhone.length < 10) {
      dynaura.error({
        title: 'Invalid Mobile Number',
        description: 'Please enter a valid 10-digit number.',
      });
      return;
    }

    const todayStr = getTodayDateString();
    if (reserveDate < todayStr) {
      dynaura.error({
        title: 'Past Date Not Allowed',
        description: 'Please select today or a future date for your reservation.',
      });
      return;
    }

    const combinedDateTime = new Date(`${reserveDate}T${reserveTime}:00`);
    if (isNaN(combinedDateTime.getTime())) {
      dynaura.error({
        title: 'Invalid Date or Time',
        description: 'Please enter a valid reservation date and time.',
      });
      return;
    }

    // Guard against past time slots for today (with a 15-minute grace window for clock skew)
    const now = new Date();
    if (combinedDateTime < new Date(now.getTime() - 15 * 60 * 1000)) {
      dynaura.error({
        title: 'Time Slot In The Past',
        description: 'Please select a future time slot for today.',
      });
      return;
    }

    isSubmittingReservationRef.current = true;
    setIsSubmittingReservation(true);
    try {
      await createReservation({
        customer_name: reserveName.trim(),
        customer_phone: cleanPhone,
        guest_count: Number(reserveGuests),
        reservation_time: combinedDateTime.toISOString(),
        special_requests: reserveNotes.trim() || undefined,
        honeypot: reserveHoneypot || undefined,
      });

      dynaura.success({
        title: 'Reservation Request Sent',
        description: `Thank you for choosing us! We received your request for ${reserveGuests} guests on ${reserveDate} at ${reserveTime}. You will receive a WhatsApp message once your table is confirmed.`,
      });
      setIsReserveSheetOpen(false);
      setReserveNotes('');
    } catch (err: unknown) {
      const message = err instanceof Error ? err.message : 'Could not complete reservation.';
      dynaura.error({
        title: 'Reservation Failed',
        description: message,
      });
    } finally {
      isSubmittingReservationRef.current = false;
      setIsSubmittingReservation(false);
    }
  };

  const handleFeedbackSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isSubmittingFeedbackRef.current || isSubmittingFeedback) return;
    if (feedbackHoneypot) return;

    const rawFeedbackPhone = feedbackPhone.trim();
    let cleanFeedbackPhone: string | undefined;
    if (rawFeedbackPhone) {
      const digits = rawFeedbackPhone.replace(/\D/g, '');
      const normalized = digits.length === 12 && digits.startsWith('91') ? digits.slice(2) : digits;
      if (!/^\d{10}$/.test(normalized) || /^(\d)\1{9}$/.test(normalized)) {
        dynaura.error({
          title: 'Invalid Mobile Number',
          description: 'Please enter a valid 10-digit mobile number or leave it blank.',
        });
        return;
      }
      cleanFeedbackPhone = normalized;
    }

    isSubmittingFeedbackRef.current = true;
    setIsSubmittingFeedback(true);
    try {
      await createFeedback({
        customer_name: feedbackName.trim() || undefined,
        customer_phone: cleanFeedbackPhone,
        rating: feedbackRating,
        comments: feedbackComment.trim() || undefined,
        honeypot: feedbackHoneypot || undefined,
      });

      setFeedbackSubmitted(true);
      dynaura.success({
        title: 'Feedback Submitted',
        description: 'Thank you for helping us improve our food and service.',
      });

      if (feedbackComment.trim()) {
        setPublicReviews((prev) => [
          {
            id: `temp-${Date.now()}`,
            customer_name: feedbackName.trim() || 'Verified Diner',
            rating: feedbackRating,
            comments: feedbackComment.trim(),
            created_at: new Date().toISOString(),
          },
          ...prev,
        ]);
      }
    } catch (err: unknown) {
      const message = err instanceof Error ? err.message : 'Failed to submit feedback.';
      dynaura.error({
        title: 'Submission Error',
        description: message,
      });
    } finally {
      isSubmittingFeedbackRef.current = false;
      setIsSubmittingFeedback(false);
    }
  };

  const scrollToSection = (id: string) => {
    const el = document.getElementById(id);
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'start' });
    } else {
      window.scrollTo({ top: 0, behavior: 'smooth' });
    }
  };

  const restaurantName = restaurant?.name || 'GuruKripa Dhaba';
  const restaurantTagline = restaurant?.tagline || 'Authentic Desi Flavors & Tandoor Specialties';
  const restaurantAddress = restaurant?.address || 'National Highway 44, Mile 14';
  const restaurantPhone = restaurant?.phone || '+91 98765 43210';
  const isOnline = restaurant?.restaurant_status !== 'OFFLINE';
  const googleReviewUrl =
    restaurant?.google_review_url ||
    `https://search.google.com/local/writereview?placeid=ChIJ${encodeURIComponent(restaurantName.replace(/\s+/g, ''))}`;

  // Infinite marquee review loop: duplicate list once when >= 2 items for seamless 50% translation
  const marqueeReviews = useMemo(() => {
    if (publicReviews.length <= 1) return publicReviews;
    return [...publicReviews, ...publicReviews];
  }, [publicReviews]);

  const isServiceUnavailable = !restaurant && chefSpecials.length === 0 && !isLoading;

  return (
    <div className="min-h-dvh bg-[#f8f6f2] dark:bg-[#0c0e12] text-neutral-900 dark:text-neutral-100 flex flex-col font-sans transition-colors duration-200 pb-[calc(5.25rem+env(safe-area-inset-bottom))] lg:pb-12">
      {/* ── Sticky Native App Bar ─────────────────────────────────────────── */}
      <header className="sticky top-0 z-40 bg-[#f8f6f2]/85 dark:bg-[#0c0e12]/85 backdrop-blur-xl border-b border-neutral-200/60 dark:border-neutral-800/60 px-4 sm:px-6 lg:px-8 pt-[max(0.75rem,env(safe-area-inset-top))] pb-3 transition-colors">
        <div className="max-w-5xl mx-auto flex items-center justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <img
              src="/appicon.svg"
              alt={restaurantName}
              className="w-10 h-10 rounded-2xl shadow-md shadow-orange-500/10 object-contain touch-tactile shrink-0"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-2 min-w-0">
                <span className="font-black text-base sm:text-lg tracking-tight font-display text-neutral-900 dark:text-white truncate">
                  {restaurantName}
                </span>
                {!isLoading && !isServiceUnavailable && (
                  <span
                    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-bold shrink-0 ${
                      isOnline
                        ? 'bg-emerald-100 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400'
                        : 'bg-amber-100 dark:bg-amber-950/60 text-amber-800 dark:text-amber-300'
                    }`}
                  >
                    <span
                      className={`w-1.5 h-1.5 rounded-full ${
                        isOnline ? 'bg-emerald-500' : 'bg-amber-500 animate-pulse'
                      }`}
                    />
                    <span>{isOnline ? 'Live' : 'Offline'}</span>
                  </span>
                )}
              </div>
              <p className="text-[11px] text-neutral-500 dark:text-neutral-400 font-medium truncate">
                {restaurantAddress}
              </p>
            </div>
          </div>

          {/* Desktop Top-Nav Links */}
          <nav className="hidden lg:flex items-center gap-1" aria-label="Primary">
            <button
              type="button"
              onClick={() => scrollToSection('menu')}
              className="px-3 py-1.5 rounded-xl text-xs font-bold text-neutral-700 dark:text-neutral-300 hover:bg-neutral-200/60 dark:hover:bg-neutral-800 transition-colors cursor-pointer"
            >
              Menu
            </button>
            <button
              type="button"
              onClick={() => setIsTableSheetOpen(true)}
              className="px-3 py-1.5 rounded-xl text-xs font-bold text-neutral-700 dark:text-neutral-300 hover:bg-neutral-200/60 dark:hover:bg-neutral-800 transition-colors cursor-pointer"
            >
              Tables
            </button>
            <button
              type="button"
              onClick={() => setIsReserveSheetOpen(true)}
              className="px-3 py-1.5 rounded-xl text-xs font-bold text-neutral-700 dark:text-neutral-300 hover:bg-neutral-200/60 dark:hover:bg-neutral-800 transition-colors cursor-pointer"
            >
              Reserve
            </button>
            <button
              type="button"
              onClick={() => scrollToSection('reviews')}
              className="px-3 py-1.5 rounded-xl text-xs font-bold text-neutral-700 dark:text-neutral-300 hover:bg-neutral-200/60 dark:hover:bg-neutral-800 transition-colors cursor-pointer"
            >
              Reviews
            </button>
          </nav>

          <div className="flex items-center gap-2 shrink-0">
            <AccountButton
              onClick={() => {
                setActiveView((v) => (v === 'account' ? 'home' : 'account'));
                window.scrollTo({ top: 0, behavior: 'smooth' });
              }}
            />
            <ThemeToggle />
          </div>
        </div>
      </header>

      {/* ── Main Content Container ────────────────────────────────────────── */}
      <main className="flex-1 max-w-5xl w-full mx-auto px-4 sm:px-6 lg:px-8 py-5 space-y-8 animate-fade-in">
        {activeView === 'account' ? (
          <CustomerAccountDrawer
            inline
            isOpen={true}
            onClose={() => setActiveView('home')}
          />
        ) : isLoading ? (
          <DelayLoader variant="home" onRetry={loadDatabaseData} />
        ) : isServiceUnavailable ? (
          <ServiceUnavailable
            onRetry={loadDatabaseData}
            isRetrying={isLoading}
          />
        ) : (
          <>
            {!isOnline && (
              <div className="px-4 py-3 rounded-2xl bg-amber-50 dark:bg-amber-950/40 border border-amber-200/80 dark:border-amber-800/40 flex items-center justify-between gap-3 text-xs">
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="w-2.5 h-2.5 rounded-full bg-amber-500 shrink-0 animate-pulse" />
                  <div className="min-w-0">
                    <div className="font-bold text-amber-900 dark:text-amber-200 uppercase tracking-wide text-[11px]">
                      Restaurant Offline • Digital Ordering Paused
                    </div>
                    <p className="text-amber-800/90 dark:text-amber-300/80 text-[11px] mt-0.5">
                      Our POS system is currently unreachable. You can browse the menu, or call us directly to place an order.
                    </p>
                  </div>
                </div>
                <a
                  href={`tel:${restaurantPhone}`}
                  className="px-3 py-1.5 rounded-xl bg-amber-200/80 dark:bg-amber-900/60 text-amber-950 dark:text-amber-100 font-bold text-[11px] shrink-0"
                >
                  Call
                </a>
              </div>
            )}

            {/* Hero Section */}
            <section className="relative overflow-hidden rounded-3xl bg-neutral-900 text-white p-6 sm:p-10 shadow-xl border border-neutral-800 animate-scale-spring">
              <div className="absolute inset-0 z-0 opacity-25 mix-blend-overlay">
                <img
                  src="https://images.unsplash.com/photo-1517248135467-4c7edcad34c4?auto=format&fit=crop&w=1400&q=80"
                  alt="Restaurant Atmosphere"
                  className="w-full h-full object-cover"
                />
              </div>
              <div className="relative z-10 space-y-4 max-w-xl">
                <div className="inline-flex items-center gap-1.5 bg-orange-500/20 text-orange-300 border border-orange-500/30 px-3 py-1 rounded-full text-[11px] font-bold">
                  <Sparkle size={14} weight="fill" className="shrink-0" />
                  <span className="truncate">{restaurantTagline}</span>
                </div>
                <h1 className="text-2xl sm:text-4xl font-black tracking-tight leading-tight font-display">
                  Farm-Fresh Recipes, Pure Flavors & Instant Table Dining.
                </h1>
                <p className="text-neutral-300 text-xs sm:text-sm leading-relaxed">
                  Slow-simmered gravies, clay-oven tandoor breads, and direct-to-kitchen mobile ordering.
                </p>

                <div className="pt-2 flex flex-wrap items-center gap-2.5">
                  <button
                    type="button"
                    onClick={() => setIsTableSheetOpen(true)}
                    className="touch-tactile bg-orange-500 hover:bg-orange-600 text-white font-bold text-xs sm:text-sm px-4 sm:px-5 py-3 rounded-2xl transition-all shadow-lg shadow-orange-500/25 flex items-center gap-2 cursor-pointer active:scale-95"
                  >
                    <Armchair size={18} weight="bold" />
                    <span>Select Table</span>
                    <ArrowRight size={14} weight="bold" />
                  </button>

                  <button
                    type="button"
                    onClick={() => setIsReserveSheetOpen(true)}
                    className="touch-tactile bg-white/10 hover:bg-white/20 text-white border border-white/20 font-bold text-xs sm:text-sm px-3.5 sm:px-4 py-3 rounded-2xl transition-all flex items-center gap-1.5 cursor-pointer backdrop-blur-sm active:scale-95"
                  >
                    <CalendarCheck size={18} weight="bold" />
                    <span>Book a Table</span>
                  </button>
                </div>
              </div>
            </section>

            {/* ── Apple Grouped Inset Menu (Dining Services & Care) ──────── */}
            <section className="space-y-2">
              <h2 className="text-xs font-bold text-neutral-400 uppercase tracking-wider px-1">
                Dining Services & Care
              </h2>
              <div className="bg-white dark:bg-neutral-800/90 rounded-2xl border border-neutral-200/80 dark:border-neutral-700/80 shadow-xs divide-y divide-neutral-100 dark:divide-neutral-700/70 overflow-hidden">
                {/* Row 1: Book Table */}
                <button
                  type="button"
                  onClick={() => setIsReserveSheetOpen(true)}
                  className="touch-tactile w-full px-4 py-3.5 flex items-center justify-between gap-3 text-left hover:bg-neutral-50 dark:hover:bg-neutral-750 transition-colors cursor-pointer"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="w-8 h-8 rounded-xl bg-emerald-50 dark:bg-emerald-950/60 text-emerald-600 dark:text-emerald-400 flex items-center justify-center shrink-0">
                      <CalendarCheck size={18} weight="bold" />
                    </div>
                    <div className="min-w-0">
                      <div className="font-bold text-xs sm:text-sm text-neutral-900 dark:text-white truncate">
                        Book a Table in Advance
                      </div>
                      <div className="text-[11px] text-neutral-500 dark:text-neutral-400 line-clamp-1">
                        Reserve dining space for family feasts or road trips.
                      </div>
                    </div>
                  </div>
                  <CaretRight size={16} weight="bold" className="text-neutral-400 shrink-0" />
                </button>

                {/* Row 2: Customer Feedback */}
                <button
                  type="button"
                  onClick={() => setIsFeedbackSheetOpen(true)}
                  className="touch-tactile w-full px-4 py-3.5 flex items-center justify-between gap-3 text-left hover:bg-neutral-50 dark:hover:bg-neutral-750 transition-colors cursor-pointer"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="w-8 h-8 rounded-xl bg-amber-50 dark:bg-amber-950/60 text-amber-600 dark:text-amber-400 flex items-center justify-center shrink-0">
                      <Star size={18} weight="fill" />
                    </div>
                    <div className="min-w-0">
                      <div className="font-bold text-xs sm:text-sm text-neutral-900 dark:text-white truncate">
                        Share Dining Feedback
                      </div>
                      <div className="text-[11px] text-neutral-500 dark:text-neutral-400 line-clamp-1">
                        Rate dish taste, hygiene, or kitchen service.
                      </div>
                    </div>
                  </div>
                  <CaretRight size={16} weight="bold" className="text-neutral-400 shrink-0" />
                </button>

                {/* Row 3: Google Reviews */}
                <a
                  href={googleReviewUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="touch-tactile w-full px-4 py-3.5 flex items-center justify-between gap-3 text-left hover:bg-neutral-50 dark:hover:bg-neutral-750 transition-colors cursor-pointer"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="w-8 h-8 rounded-xl bg-blue-50 dark:bg-blue-950/60 text-blue-600 dark:text-blue-400 flex items-center justify-center shrink-0">
                      <GoogleLogo size={18} weight="bold" />
                    </div>
                    <div className="min-w-0">
                      <div className="font-bold text-xs sm:text-sm text-neutral-900 dark:text-white truncate">
                        Post a Google Maps Review
                      </div>
                      <div className="text-[11px] text-neutral-500 dark:text-neutral-400 line-clamp-1">
                        Help other travelers locate authentic dhaba meals.
                      </div>
                    </div>
                  </div>
                  <ArrowUpRight size={16} weight="bold" className="text-neutral-400 shrink-0" />
                </a>

                {/* Row 4: Phone Support */}
                <a
                  href={`tel:${restaurantPhone}`}
                  className="touch-tactile w-full px-4 py-3.5 flex items-center justify-between gap-3 text-left hover:bg-neutral-50 dark:hover:bg-neutral-750 transition-colors cursor-pointer"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="w-8 h-8 rounded-xl bg-orange-50 dark:bg-orange-950/60 text-orange-600 dark:text-orange-400 flex items-center justify-center shrink-0">
                      <Phone size={18} weight="bold" />
                    </div>
                    <div className="min-w-0">
                      <div className="font-bold text-xs sm:text-sm text-neutral-900 dark:text-white truncate">
                        Call Restaurant: {restaurantPhone}
                      </div>
                      <div className="text-[11px] text-neutral-500 dark:text-neutral-400 line-clamp-1">
                        Open daily for dining, highway takeaway & queries.
                      </div>
                    </div>
                  </div>
                  <ArrowRight size={16} weight="bold" className="text-neutral-400 shrink-0" />
                </a>

                {/* Row 5: 7-Visit Loyalty Program */}
                <div className="w-full px-4 py-3.5 flex items-center justify-between gap-3 text-left bg-gradient-to-r from-amber-50/50 to-orange-50/30 dark:from-amber-950/30 dark:to-orange-950/20">
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="w-8 h-8 rounded-xl bg-amber-100 dark:bg-amber-950/70 text-amber-700 dark:text-amber-400 flex items-center justify-center shrink-0">
                      <Gift size={18} weight="fill" />
                    </div>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-bold text-xs sm:text-sm text-neutral-900 dark:text-white">
                          7-Visit Loyalty Milestone
                        </span>
                        <span className="text-[10px] font-black uppercase tracking-wider text-amber-800 dark:text-amber-300 bg-amber-200/70 dark:bg-amber-900/60 px-2 py-0.5 rounded-full">
                          50% OFF / Free Meal
                        </span>
                      </div>
                      <div className="text-[11px] text-neutral-500 dark:text-neutral-400 mt-0.5 line-clamp-2">
                        Link your mobile number at checkout; every dining visit counts towards your 7th visit celebration reward.
                      </div>
                    </div>
                  </div>
                  <Sparkle size={16} weight="fill" className="text-amber-500 shrink-0" />
                </div>
              </div>
            </section>

            {/* ── Chef Recommended Dishes (Database Powered) ──────────────── */}
            <section id="menu" className="space-y-3 scroll-mt-20">
              <div className="flex items-center justify-between border-b border-neutral-200/60 dark:border-neutral-800 pb-2 gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <Sparkle size={18} weight="fill" className="text-orange-500 shrink-0" />
                  <h2 className="text-sm sm:text-base font-black tracking-tight font-display text-neutral-900 dark:text-white uppercase truncate">
                    Chef Recommended Dishes
                  </h2>
                </div>
                <button
                  type="button"
                  onClick={() => setIsMenuModalOpen(true)}
                  className="text-xs font-bold text-orange-600 dark:text-orange-400 hover:underline flex items-center gap-1 cursor-pointer shrink-0"
                >
                  <span>Full Menu</span>
                  <ArrowRight size={12} weight="bold" />
                </button>
              </div>

              {chefSpecials.length > 0 ? (
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
                  {chefSpecials.slice(0, 6).map((dish) => (
                    <button
                      type="button"
                      key={dish.id}
                      onClick={() => setIsTableSheetOpen(true)}
                      className="touch-tactile text-left bg-white dark:bg-neutral-800/90 rounded-2xl border border-neutral-200/80 dark:border-neutral-700/80 overflow-hidden shadow-xs flex flex-col justify-between cursor-pointer group min-w-0"
                    >
                      <div className="relative h-40 w-full overflow-hidden bg-neutral-100 dark:bg-neutral-900">
                        <img
                          src={dish.image_url || 'https://images.unsplash.com/photo-1546833999-b9f581a1996d?auto=format&fit=crop&w=600&q=80'}
                          alt={dish.name}
                          className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-300"
                        />
                        <div className="absolute top-2 left-2">
                          {dish.is_veg ? (
                            <span className="inline-flex items-center gap-1 bg-white/95 dark:bg-neutral-900/95 text-emerald-700 dark:text-emerald-400 text-[10px] font-extrabold px-2 py-0.5 rounded-full border border-emerald-300/60 dark:border-emerald-700 shadow-xs">
                              <Plant size={12} weight="fill" />
                              <span>Veg</span>
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 bg-white/95 dark:bg-neutral-900/95 text-rose-700 dark:text-rose-400 text-[10px] font-extrabold px-2 py-0.5 rounded-full border border-rose-300/60 dark:border-rose-700 shadow-xs">
                              <Flame size={12} weight="fill" />
                              <span>Non-Veg</span>
                            </span>
                          )}
                        </div>
                        {dish.preparation_time_minutes && (
                          <div className="absolute bottom-2 right-2 bg-neutral-950/80 text-white text-[10px] font-bold px-2 py-0.5 rounded-md flex items-center gap-1 backdrop-blur-xs tabular-nums">
                            <Clock size={12} weight="bold" />
                            <span>{dish.preparation_time_minutes} min</span>
                          </div>
                        )}
                      </div>

                      <div className="p-4 flex-1 w-full flex flex-col justify-between space-y-2 min-w-0">
                        <div className="min-w-0">
                          <h3 className="font-bold text-sm text-neutral-900 dark:text-white line-clamp-1">
                            {dish.name}
                          </h3>
                          <p className="text-xs text-neutral-500 dark:text-neutral-400 mt-1 line-clamp-2 leading-relaxed">
                            {dish.description || 'Authentic preparation with fresh kitchen ingredients.'}
                          </p>
                        </div>

                        <div className="pt-2 border-t border-neutral-100 dark:border-neutral-700 flex items-center justify-between gap-2">
                          <span className="text-sm font-black text-neutral-900 dark:text-white font-mono tabular-nums">
                            ₹{Math.round(dish.base_price_paise / 100)}
                          </span>
                          <span className="text-orange-600 dark:text-orange-400 font-bold text-xs flex items-center gap-1 shrink-0">
                            <span>Order</span>
                            <ArrowRight size={12} weight="bold" />
                          </span>
                        </div>
                      </div>
                    </button>
                  ))}
                </div>
              ) : (
                <div className="p-4 rounded-2xl bg-white dark:bg-neutral-800/60 border border-neutral-200/60 dark:border-neutral-800 text-center text-xs text-neutral-500 dark:text-neutral-400">
                  Kitchen is currently preparing today&apos;s specials. Tap above to select your table and view live items.
                </div>
              )}
            </section>

            {/* ── Guest Reviews & Stories (Live Database Autoscroll) ──────── */}
            <section id="reviews" className="space-y-3 scroll-mt-20">
              <div className="flex items-center justify-between border-b border-neutral-200/60 dark:border-neutral-800 pb-2 gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <Star size={18} weight="fill" className="text-amber-500 shrink-0" />
                  <h2 className="text-sm sm:text-base font-black tracking-tight font-display text-neutral-900 dark:text-white uppercase truncate">
                    Customer Reviews
                  </h2>
                </div>
                <button
                  type="button"
                  onClick={() => setIsFeedbackSheetOpen(true)}
                  className="text-xs font-bold text-orange-600 dark:text-orange-400 hover:underline flex items-center gap-1 cursor-pointer shrink-0"
                >
                  <span>Leave Feedback</span>
                  <ArrowRight size={12} weight="bold" />
                </button>
              </div>

              {publicReviews.length > 0 ? (
                <div className="relative w-full overflow-hidden py-1">
                  {/* Apple-style subtle edge fade masks when multiple reviews scroll */}
                  {publicReviews.length > 1 && (
                    <>
                      <div className="pointer-events-none absolute left-0 top-0 bottom-0 w-8 sm:w-16 bg-gradient-to-r from-[#f8f6f2] dark:from-[#0c0e12] to-transparent z-10" />
                      <div className="pointer-events-none absolute right-0 top-0 bottom-0 w-8 sm:w-16 bg-gradient-to-l from-[#f8f6f2] dark:from-[#0c0e12] to-transparent z-10" />
                    </>
                  )}

                  <div
                    className={`flex gap-3 py-1 ${
                      publicReviews.length > 1
                        ? 'animate-marquee'
                        : 'justify-center'
                    }`}
                  >
                    {marqueeReviews.map((rev, idx) => (
                      <div
                        key={`${rev.id}-${idx}`}
                        className="w-[280px] sm:w-[320px] shrink-0 bg-white dark:bg-neutral-800/90 rounded-2xl p-4 border border-neutral-200/70 dark:border-neutral-700/60 shadow-xs flex flex-col justify-between space-y-3 select-none min-w-0"
                      >
                        <div className="space-y-2 min-w-0">
                          <div className="flex items-center justify-between gap-2">
                            <div className="flex items-center gap-0.5 text-amber-400">
                              {[1, 2, 3, 4, 5].map((s) => (
                                <Star
                                  key={s}
                                  size={13}
                                  weight={s <= rev.rating ? 'fill' : 'regular'}
                                  className={s <= rev.rating ? 'text-amber-400' : 'text-neutral-300 dark:text-neutral-600'}
                                />
                              ))}
                            </div>
                            <span className="text-[10px] text-neutral-400 font-medium tabular-nums shrink-0">
                              {new Date(rev.created_at).toLocaleDateString()}
                            </span>
                          </div>

                          <p className="text-xs text-neutral-700 dark:text-neutral-200 italic leading-relaxed line-clamp-3">
                            &ldquo;{rev.comments || 'Great dining experience!'}&rdquo;
                          </p>

                          {rev.resolution_note && (
                            <div className="p-2 rounded-xl bg-orange-50/80 dark:bg-orange-950/40 border border-orange-200/60 dark:border-orange-900/40 text-[10px] space-y-0.5">
                              <span className="font-bold text-orange-800 dark:text-orange-300 block">
                                Manager Note:
                              </span>
                              <p className="text-neutral-600 dark:text-neutral-300 line-clamp-2">
                                {rev.resolution_note}
                              </p>
                            </div>
                          )}
                        </div>

                        <div className="pt-2 border-t border-neutral-100 dark:border-neutral-700/60 flex items-center justify-between gap-2 text-xs">
                          <div className="flex items-center gap-2 min-w-0">
                            <div className="w-6 h-6 rounded-full bg-orange-500/10 text-orange-600 dark:text-orange-400 font-bold text-[10px] flex items-center justify-center uppercase shrink-0">
                              {(rev.customer_name || 'V')[0]}
                            </div>
                            <span className="font-bold text-neutral-900 dark:text-white truncate">
                              {rev.customer_name || 'Valued Diner'}
                            </span>
                          </div>
                          <span className="text-[10px] font-semibold text-emerald-600 dark:text-emerald-400 flex items-center gap-1 shrink-0">
                            <CheckCircle size={12} weight="bold" /> Verified Guest
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              ) : (
                <div className="p-6 rounded-2xl bg-white dark:bg-neutral-800/60 border border-neutral-200/60 dark:border-neutral-800 text-center space-y-3">
                  <div className="w-10 h-10 mx-auto rounded-full bg-amber-50 dark:bg-amber-950/40 text-amber-500 flex items-center justify-center">
                    <ChatCircleDots size={22} weight="bold" />
                  </div>
                  <div className="space-y-1">
                    <p className="text-xs font-bold text-neutral-800 dark:text-neutral-200">
                      No diner reviews yet
                    </p>
                    <p className="text-[11px] text-neutral-500 dark:text-neutral-400">
                      Dined with us recently? Be the first to share your dining experience!
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => setIsFeedbackSheetOpen(true)}
                    className="touch-tactile inline-flex items-center gap-1.5 px-4 py-2 bg-orange-600 hover:bg-orange-700 text-white rounded-xl text-xs font-bold shadow-xs cursor-pointer"
                  >
                    <ChatCircleDots size={16} weight="bold" />
                    <span>Write the First Review</span>
                  </button>
                </div>
              )}
            </section>
          </>
        )}
      </main>

      {/* ── Floating Menu Button (Browse Menu Anytime) ────────────────────── */}
      {activeView === 'home' &&
        !isLoading &&
        !isServiceUnavailable &&
        !isTableSheetOpen &&
        !isReserveSheetOpen &&
        !isFeedbackSheetOpen &&
        !isMenuModalOpen && (
          <button
            type="button"
            onClick={() => setIsMenuModalOpen(true)}
            aria-label="Open full menu"
            className="touch-tactile fixed right-4 bottom-[calc(4.75rem+env(safe-area-inset-bottom))] lg:bottom-6 z-40 inline-flex items-center gap-2 px-4 py-3 rounded-full bg-neutral-900 dark:bg-white text-white dark:text-neutral-900 font-black text-xs shadow-xl border border-white/15 dark:border-neutral-200 active:scale-95 cursor-pointer"
          >
            <ForkKnife size={18} weight="fill" className="text-orange-400 dark:text-orange-600" />
            <span>Menu</span>
          </button>
        )}

      {/* ── Floating Full Menu Window ─────────────────────────────────────── */}
      {isMenuModalOpen && (
        <div
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-sm flex items-end sm:items-center justify-center sm:p-4 animate-fade-in"
          onClick={() => setIsMenuModalOpen(false)}
          role="dialog"
          aria-modal="true"
          aria-label="Full Menu"
        >
          <div
            className="w-full sm:max-w-2xl max-h-[88dvh] bg-white dark:bg-[#16181e] rounded-t-[28px] sm:rounded-[28px] border border-neutral-200/80 dark:border-white/10 shadow-2xl flex flex-col overflow-hidden animate-slide-up-spring"
            onClick={(e) => e.stopPropagation()}
          >
            {/* Header */}
            <div className="px-4 sm:px-5 pt-4 pb-3 border-b border-neutral-200/70 dark:border-white/10 space-y-3 shrink-0">
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="w-9 h-9 shrink-0 rounded-2xl bg-orange-50 dark:bg-orange-950/50 text-orange-600 dark:text-orange-400 flex items-center justify-center">
                    <ForkKnife size={18} weight="fill" />
                  </span>
                  <div className="min-w-0">
                    <h2 className="font-extrabold font-display text-base text-neutral-900 dark:text-neutral-100 truncate">
                      {restaurant?.name || 'GuruKripa Dhaba'} Menu
                    </h2>
                    <p className="text-[11px] text-neutral-500 dark:text-neutral-400 truncate">
                      Browse dishes • Select a table to place an order
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => setIsMenuModalOpen(false)}
                  className="w-9 h-9 shrink-0 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-700 dark:text-neutral-300 flex items-center justify-center transition-colors cursor-pointer touch-tactile"
                  aria-label="Close menu"
                >
                  <X size={16} weight="bold" />
                </button>
              </div>

              {/* Search + Veg/Non-Veg Filter */}
              <div className="flex flex-col sm:flex-row gap-2">
                <div className="relative flex-1">
                  <MagnifyingGlass
                    size={15}
                    weight="bold"
                    className="absolute left-3 top-1/2 -translate-y-1/2 text-neutral-400 pointer-events-none"
                  />
                  <input
                    type="text"
                    value={menuSearch}
                    onChange={(e) => setMenuSearch(e.target.value)}
                    placeholder="Search dishes..."
                    className="w-full min-h-[40px] bg-neutral-100 dark:bg-white/5 border border-transparent focus:border-[#c21807] rounded-xl pl-9 pr-8 py-2 text-base sm:text-sm text-neutral-900 dark:text-neutral-100 placeholder:text-neutral-400 focus:outline-none"
                  />
                  {menuSearch && (
                    <button
                      type="button"
                      onClick={() => setMenuSearch('')}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 text-neutral-400 hover:text-neutral-700 dark:hover:text-neutral-200 cursor-pointer"
                      aria-label="Clear menu search"
                    >
                      <X size={14} weight="bold" />
                    </button>
                  )}
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  {(['all', 'veg', 'non-veg'] as const).map((type) => (
                    <button
                      key={type}
                      type="button"
                      onClick={() => setMenuDietFilter(type)}
                      className={`min-h-[38px] px-3 rounded-xl text-xs font-bold capitalize transition-colors cursor-pointer touch-tactile ${
                        menuDietFilter === type
                          ? 'bg-[#c21807] text-white'
                          : 'bg-neutral-100 dark:bg-white/5 text-neutral-600 dark:text-neutral-300 hover:bg-neutral-200/70 dark:hover:bg-white/10'
                      }`}
                    >
                      {type === 'non-veg' ? 'Non-Veg' : type}
                    </button>
                  ))}
                </div>
              </div>
            </div>

            {/* Scrollable Dishes List */}
            <div className="flex-1 overflow-y-auto p-4 sm:p-5 space-y-5">
              {(() => {
                const q = menuSearch.trim().toLowerCase();
                const matching = chefSpecials.filter((item) => {
                  if (menuDietFilter === 'veg' && !item.is_veg) return false;
                  if (menuDietFilter === 'non-veg' && item.is_veg) return false;
                  if (q && !item.name.toLowerCase().includes(q) && !item.description?.toLowerCase().includes(q)) {
                    return false;
                  }
                  return true;
                });

                if (matching.length === 0) {
                  return (
                    <div className="py-12 text-center space-y-2.5">
                      <BowlFood size={32} weight="duotone" className="mx-auto text-orange-500" />
                      <p className="text-sm font-bold text-neutral-900 dark:text-neutral-100">No dishes match your filter</p>
                      <button
                        type="button"
                        onClick={() => {
                          setMenuSearch('');
                          setMenuDietFilter('all');
                        }}
                        className="px-4 py-2 rounded-xl bg-orange-50 dark:bg-orange-950/40 text-orange-600 dark:text-orange-300 text-xs font-bold cursor-pointer"
                      >
                        Reset Filters
                      </button>
                    </div>
                  );
                }

                const sections =
                  menuCategories.length > 0
                    ? menuCategories
                        .map((cat) => ({
                          id: cat.id,
                          name: cat.name,
                          items: matching.filter((i) => i.category_id === cat.id),
                        }))
                        .filter((s) => s.items.length > 0)
                    : [{ id: 'all', name: 'Menu', items: matching }];

                return sections.map((section) => (
                  <section key={section.id} className="space-y-2.5">
                    <h3 className="text-xs font-black uppercase tracking-wider text-neutral-500 dark:text-neutral-400">
                      {section.name}
                    </h3>
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                      {section.items.map((item) => (
                        <div
                          key={item.id}
                          className="p-3 rounded-2xl border border-neutral-200/80 dark:border-white/10 bg-neutral-50/70 dark:bg-white/[0.03] flex items-start justify-between gap-3"
                        >
                          <div className="min-w-0 flex-1 space-y-1">
                            <div className="flex items-center gap-1.5 min-w-0">
                              <span
                                className={`w-3.5 h-3.5 shrink-0 rounded-xs border-2 flex items-center justify-center ${
                                  item.is_veg
                                    ? 'border-emerald-600 dark:border-emerald-400'
                                    : 'border-rose-600 dark:border-rose-400'
                                }`}
                              >
                                <span
                                  className={`w-1.5 h-1.5 rounded-full ${
                                    item.is_veg
                                      ? 'bg-emerald-600 dark:bg-emerald-400'
                                      : 'bg-rose-600 dark:bg-rose-400'
                                  }`}
                                />
                              </span>
                              <span className="font-bold text-sm text-neutral-900 dark:text-neutral-100 truncate">
                                {item.name}
                              </span>
                            </div>
                            {item.description && (
                              <p className="text-xs text-neutral-500 dark:text-neutral-400 line-clamp-2">
                                {item.description}
                              </p>
                            )}
                          </div>
                          <span className="shrink-0 font-extrabold text-sm text-neutral-900 dark:text-neutral-100 tabular-nums">
                            ₹{(item.base_price_paise / 100).toFixed(0)}
                          </span>
                        </div>
                      ))}
                    </div>
                  </section>
                ));
              })()}
            </div>

            {/* Footer CTA */}
            <div className="px-4 sm:px-5 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] border-t border-neutral-200/70 dark:border-white/10 bg-neutral-50/80 dark:bg-white/[0.02] shrink-0">
              <button
                type="button"
                onClick={() => {
                  setIsMenuModalOpen(false);
                  setIsTableSheetOpen(true);
                }}
                className="w-full min-h-[46px] rounded-2xl bg-[#c21807] hover:bg-[#a91c12] text-white text-sm font-extrabold flex items-center justify-center gap-2 cursor-pointer shadow-sm touch-tactile"
              >
                <Armchair size={17} weight="bold" />
                <span>Select Table to Order</span>
                <ArrowRight size={15} weight="bold" />
              </button>
            </div>
          </div>
        </div>
      )}

      {/* ── Fixed Mobile Bottom Navigation Bar ──────────────────────────────── */}
      <nav
        aria-label="Mobile navigation"
        className="fixed bottom-0 left-0 right-0 z-40 bg-white/92 dark:bg-neutral-900/92 backdrop-blur-xl border-t border-neutral-200/80 dark:border-neutral-800 px-2 pt-2 pb-[max(0.5rem,env(safe-area-inset-bottom))] lg:hidden flex items-center justify-around shadow-lg"
      >
        <button
          type="button"
          onClick={() => {
            setActiveView('home');
            setTimeout(() => scrollToSection('menu'), 40);
          }}
          className={`touch-tactile flex-1 flex flex-col items-center gap-0.5 py-1 text-[10px] font-bold cursor-pointer ${
            activeView === 'home'
              ? 'text-orange-600 dark:text-orange-400'
              : 'text-neutral-600 dark:text-neutral-400 hover:text-orange-600'
          }`}
        >
          <ForkKnife size={20} weight={activeView === 'home' ? 'fill' : 'bold'} />
          <span>Menu</span>
        </button>

        <button
          type="button"
          onClick={() => setIsTableSheetOpen(true)}
          className="touch-tactile flex-1 flex flex-col items-center gap-0.5 py-1 text-[10px] font-bold text-neutral-600 dark:text-neutral-400 hover:text-orange-600 cursor-pointer"
        >
          <Armchair size={20} weight="bold" />
          <span>Tables</span>
        </button>

        <button
          type="button"
          onClick={() => setIsReserveSheetOpen(true)}
          className="touch-tactile flex-1 flex flex-col items-center gap-0.5 py-1 text-[10px] font-bold text-neutral-600 dark:text-neutral-400 hover:text-orange-600 cursor-pointer"
        >
          <CalendarCheck size={20} weight="bold" />
          <span>Reserve</span>
        </button>

        <button
          type="button"
          onClick={() => {
            setActiveView('home');
            setTimeout(() => scrollToSection('reviews'), 40);
          }}
          className="touch-tactile flex-1 flex flex-col items-center gap-0.5 py-1 text-[10px] font-bold text-neutral-600 dark:text-neutral-400 hover:text-orange-600 cursor-pointer"
        >
          <Star size={20} weight="bold" />
          <span>Reviews</span>
        </button>

        <button
          type="button"
          onClick={() => {
            setActiveView('account');
            window.scrollTo({ top: 0, behavior: 'smooth' });
          }}
          className={`touch-tactile flex-1 flex flex-col items-center gap-0.5 py-1 text-[10px] font-bold cursor-pointer ${
            activeView === 'account'
              ? 'text-orange-600 dark:text-orange-400'
              : 'text-neutral-600 dark:text-neutral-400 hover:text-orange-600'
          }`}
        >
          <User size={20} weight={activeView === 'account' ? 'fill' : 'bold'} />
          <span>Account</span>
        </button>
      </nav>

      {/* ── Visual Table Picker Bottom Sheet ──────────────────────────────── */}
      <TablePickerSheet
        isOpen={isTableSheetOpen}
        onClose={() => setIsTableSheetOpen(false)}
      />

      {/* ── Table Reservation Bottom Sheet ────────────────────────────────── */}
      {isReserveSheetOpen && (
        <div
          className="fixed inset-0 z-50 flex items-end sm:items-center justify-center p-0 sm:p-4 bg-neutral-950/60 backdrop-blur-xs animate-fade-in"
          onClick={(e) => {
            if (e.target === e.currentTarget) setIsReserveSheetOpen(false);
          }}
        >
          <div className="w-full sm:max-w-md bg-white dark:bg-neutral-900 rounded-t-3xl sm:rounded-3xl p-6 pb-[max(1.5rem,env(safe-area-inset-bottom))] border-t sm:border border-neutral-200 dark:border-neutral-800 shadow-2xl space-y-4 max-h-[90dvh] overflow-y-auto animate-slide-up-spring">
            <div className="flex items-center justify-between border-b border-neutral-100 dark:border-neutral-800 pb-3">
              <div className="flex items-center gap-2 font-black text-neutral-900 dark:text-white min-w-0">
                <CalendarCheck size={20} weight="bold" className="text-emerald-500 shrink-0" />
                <span className="truncate">Reserve a Dining Table</span>
              </div>
              <button
                type="button"
                onClick={() => setIsReserveSheetOpen(false)}
                aria-label="Close reservation sheet"
                className="text-neutral-400 hover:text-neutral-600 p-1.5 rounded-xl cursor-pointer shrink-0"
              >
                <X size={18} weight="bold" />
              </button>
            </div>

            <form onSubmit={handleReservationSubmit} className="space-y-3 text-xs">
              {/* PentAGI Honeypot */}
              <input
                type="text"
                name="company_website"
                value={reserveHoneypot}
                onChange={(e) => setReserveHoneypot(e.target.value)}
                tabIndex={-1}
                aria-hidden="true"
                style={{ display: 'none' }}
              />

              <div>
                <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                  Full Name
                </label>
                <input
                  type="text"
                  required
                  placeholder="e.g. Ramesh Sharma"
                  value={reserveName}
                  onChange={(e) => setReserveName(e.target.value)}
                  className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-emerald-500/20"
                />
              </div>

              <div>
                <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                  Mobile Number (10 Digits)
                </label>
                <input
                  type="tel"
                  required
                  maxLength={10}
                  placeholder="e.g. 9876543210"
                  value={reservePhone}
                  onChange={(e) => setReservePhone(e.target.value)}
                  className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-emerald-500/20"
                />
              </div>

              <div className="grid grid-cols-2 gap-2.5">
                <div className="min-w-0">
                  <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                    Date
                  </label>
                  <input
                    type="date"
                    required
                    min={getTodayDateString()}
                    value={reserveDate}
                    onChange={(e) => {
                      const val = e.target.value;
                      const minVal = getTodayDateString();
                      if (val && val < minVal) {
                        dynaura.warning({
                          title: 'Date Adjusted',
                          description: 'Reservation date cannot be before today.',
                        });
                        setReserveDate(minVal);
                        if (reserveTime < getCurrentTimeString()) {
                          setReserveTime(getDefaultReserveTime());
                        }
                      } else {
                        setReserveDate(val);
                        if (val === minVal && reserveTime < getCurrentTimeString()) {
                          setReserveTime(getDefaultReserveTime());
                        }
                      }
                    }}
                    className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-emerald-500/20"
                  />
                </div>
                <div className="min-w-0">
                  <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                    Time
                  </label>
                  <input
                    type="time"
                    required
                    min={reserveDate === getTodayDateString() ? getCurrentTimeString() : undefined}
                    value={reserveTime}
                    onChange={(e) => {
                      const val = e.target.value;
                      if (reserveDate === getTodayDateString()) {
                        const cur = getCurrentTimeString();
                        if (val && val < cur) {
                          dynaura.warning({
                            title: 'Time Adjusted',
                            description: 'Reservation time cannot be in the past.',
                          });
                          setReserveTime(getDefaultReserveTime());
                          return;
                        }
                      }
                      setReserveTime(val);
                    }}
                    className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-emerald-500/20"
                  />
                </div>
              </div>

              <div>
                <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1 flex items-center justify-between">
                  <span>Guest Count</span>
                  <span className="font-mono tabular-nums text-emerald-600 dark:text-emerald-400 font-bold">
                    {reserveGuests} Guests
                  </span>
                </label>
                <div className="flex gap-2">
                  {[2, 4, 6, 8, 12].map((num) => (
                    <button
                      key={num}
                      type="button"
                      onClick={() => setReserveGuests(num)}
                      className={`touch-tactile flex-1 py-2 rounded-xl font-bold text-xs border transition-colors cursor-pointer tabular-nums ${
                        reserveGuests === num
                          ? 'bg-emerald-500 text-white border-emerald-500'
                          : 'bg-neutral-50 dark:bg-neutral-800 border-neutral-200 dark:border-neutral-700 text-neutral-700 dark:text-neutral-300'
                      }`}
                    >
                      {num}
                    </button>
                  ))}
                </div>
              </div>

              <div>
                <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                  Special Notes (Optional)
                </label>
                <textarea
                  rows={2}
                  maxLength={300}
                  placeholder="e.g. High chair, birthday table..."
                  value={reserveNotes}
                  onChange={(e) => setReserveNotes(e.target.value)}
                  className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-emerald-500/20 resize-none"
                />
              </div>

              <div className="text-[11px] text-neutral-500 dark:text-neutral-400 text-center flex items-center justify-center gap-1.5 py-0.5">
                <ChatCircleDots size={14} className="text-emerald-500 shrink-0" />
                <span>We review table availability and notify you directly on WhatsApp.</span>
              </div>

              <button
                type="submit"
                disabled={isSubmittingReservation || !reserveName.trim() || !reservePhone.trim()}
                className="touch-tactile w-full bg-emerald-600 hover:bg-emerald-700 active:scale-95 disabled:opacity-40 text-white font-bold py-3 rounded-2xl transition-all shadow-md flex items-center justify-center gap-2 cursor-pointer"
              >
                <CalendarCheck size={16} weight="bold" />
                <span>{isSubmittingReservation ? 'Sending Request...' : 'Request Table Reservation'}</span>
              </button>
            </form>
          </div>
        </div>
      )}

      {/* ── Dining Feedback Bottom Sheet ──────────────────────────────────── */}
      {isFeedbackSheetOpen && (
        <div
          className="fixed inset-0 z-50 flex items-end sm:items-center justify-center p-0 sm:p-4 bg-neutral-950/60 backdrop-blur-xs animate-fade-in"
          onClick={(e) => {
            if (e.target === e.currentTarget) {
              setIsFeedbackSheetOpen(false);
              setFeedbackSubmitted(false);
            }
          }}
        >
          <div className="w-full sm:max-w-md bg-white dark:bg-neutral-900 rounded-t-3xl sm:rounded-3xl p-6 pb-[max(1.5rem,env(safe-area-inset-bottom))] border-t sm:border border-neutral-200 dark:border-neutral-800 shadow-2xl space-y-4 max-h-[90dvh] overflow-y-auto animate-slide-up-spring">
            <div className="flex items-center justify-between border-b border-neutral-100 dark:border-neutral-800 pb-3">
              <div className="flex items-center gap-2 font-black text-neutral-900 dark:text-white min-w-0">
                <ChatCircleDots size={20} weight="bold" className="text-orange-500 shrink-0" />
                <span className="truncate">Guest Experience & Review</span>
              </div>
              <button
                type="button"
                onClick={() => {
                  setIsFeedbackSheetOpen(false);
                  setFeedbackSubmitted(false);
                }}
                aria-label="Close feedback sheet"
                className="text-neutral-400 hover:text-neutral-600 p-1.5 rounded-xl cursor-pointer shrink-0"
              >
                <X size={18} weight="bold" />
              </button>
            </div>

            {feedbackSubmitted ? (
              <div className="text-center py-6 space-y-4 animate-scale-spring">
                <div className="w-14 h-14 bg-emerald-50 dark:bg-emerald-950/60 text-emerald-600 dark:text-emerald-400 rounded-2xl flex items-center justify-center mx-auto">
                  <CheckCircle size={32} weight="bold" />
                </div>
                <div className="space-y-1">
                  <h3 className="font-black text-lg text-neutral-900 dark:text-white">
                    Feedback Received
                  </h3>
                  <p className="text-xs text-neutral-500 dark:text-neutral-400 leading-relaxed max-w-xs mx-auto">
                    Your remarks have been forwarded directly to restaurant management.
                  </p>
                </div>

                {feedbackRating >= 4 && (
                  <div className="p-4 bg-amber-50 dark:bg-amber-950/40 rounded-2xl border border-amber-200/80 dark:border-amber-800/60 space-y-2 text-left">
                    <div className="flex items-center gap-2 text-xs font-bold text-amber-900 dark:text-amber-200">
                      <GoogleLogo size={16} weight="bold" className="text-amber-600 shrink-0" />
                      <span>Enjoyed your meal? Share it on Google!</span>
                    </div>
                    <p className="text-[11px] text-amber-800/80 dark:text-amber-300/80">
                      A quick Google review helps fellow highway travelers discover authentic food.
                    </p>
                    <a
                      href={googleReviewUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="touch-tactile w-full inline-flex items-center justify-center gap-1.5 bg-amber-600 hover:bg-amber-700 text-white font-bold py-2.5 px-3 rounded-xl text-xs transition-colors shadow-xs"
                    >
                      <span>Post on Google Reviews</span>
                      <ArrowUpRight size={14} weight="bold" />
                    </a>
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => {
                    setIsFeedbackSheetOpen(false);
                    setFeedbackSubmitted(false);
                  }}
                  className="touch-tactile w-full py-2.5 bg-neutral-900 dark:bg-neutral-800 text-white font-bold text-xs rounded-xl cursor-pointer"
                >
                  Done
                </button>
              </div>
            ) : (
              <form onSubmit={handleFeedbackSubmit} className="space-y-3 text-xs">
                {/* PentAGI Honeypot */}
                <input
                  type="text"
                  name="user_homepage"
                  value={feedbackHoneypot}
                  onChange={(e) => setFeedbackHoneypot(e.target.value)}
                  tabIndex={-1}
                  aria-hidden="true"
                  style={{ display: 'none' }}
                />

                <div className="space-y-1 text-center">
                  <label className="block font-bold text-neutral-700 dark:text-neutral-300">
                    How was your food and service?
                  </label>
                  <div className="flex justify-center gap-2 pt-1">
                    {[1, 2, 3, 4, 5].map((star) => (
                      <button
                        key={star}
                        type="button"
                        onClick={() => setFeedbackRating(star)}
                        className="touch-tactile p-1 text-amber-400 active:scale-125 transition-transform cursor-pointer"
                      >
                        <Star
                          size={28}
                          weight={feedbackRating >= star ? 'fill' : 'regular'}
                          className={feedbackRating >= star ? 'text-amber-400' : 'text-neutral-300 dark:text-neutral-600'}
                        />
                      </button>
                    ))}
                  </div>
                </div>

                <div>
                  <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                    Comments or Suggestions
                  </label>
                  <textarea
                    rows={3}
                    maxLength={600}
                    placeholder="Tell us about the flavors, warmth, service speed..."
                    value={feedbackComment}
                    onChange={(e) => setFeedbackComment(e.target.value)}
                    className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2 text-base sm:text-sm text-neutral-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-orange-500/20 resize-none"
                  />
                </div>

                <div className="grid grid-cols-2 gap-2.5">
                  <div className="min-w-0">
                    <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                      Name
                    </label>
                    <input
                      type="text"
                      placeholder="e.g. Priya"
                      required
                      minLength={1}
                      value={feedbackName}
                      onChange={(e) => setFeedbackName(e.target.value)}
                      className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2 text-base sm:text-sm text-neutral-900 dark:text-white"
                    />
                  </div>
                  <div className="min-w-0">
                    <label className="block font-bold text-neutral-700 dark:text-neutral-300 mb-1">
                      Phone
                    </label>
                    <input
                      type="tel"
                      placeholder="e.g. 9876543210"
                      required
                      pattern="[+]?[0-9 ]{10,16}"
                      value={feedbackPhone}
                      onChange={(e) => setFeedbackPhone(e.target.value)}
                      className="w-full bg-neutral-50 dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 rounded-xl px-3 py-2 text-base sm:text-sm text-neutral-900 dark:text-white"
                    />
                  </div>
                </div>

                <button
                  type="submit"
                  disabled={isSubmittingFeedback}
                  className="touch-tactile w-full bg-orange-500 hover:bg-orange-600 active:scale-95 disabled:opacity-40 text-white font-bold py-2.5 rounded-xl transition-all shadow-md flex items-center justify-center gap-1.5 cursor-pointer"
                >
                  <ChatCircleDots size={16} weight="bold" />
                  <span>{isSubmittingFeedback ? 'Submitting...' : 'Submit Feedback'}</span>
                </button>
              </form>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
