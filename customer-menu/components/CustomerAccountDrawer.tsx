'use client';

import { claimPointsCoupon } from '@/lib/api';
import { useState, useEffect, useMemo, useRef } from 'react';
import {
  User,
  X,
  Receipt,
  Ticket,
  Sparkle,
  Phone,
  Check,
  PencilSimple,
  SignOut,
  Fire,
  ChefHat,
  ArrowRight,
  Copy,
  Clock,
  CheckCircle,
  ArrowsClockwise,
} from '@phosphor-icons/react';
import { clearDinerSession, dinerHeaders, phoneSignInEnabled } from '@/lib/diner-session';
import { getCustomerOrders, getCustomerLoyalty, getCoupons, getCustomerSummary, updateCustomerProfile, lookupCustomerName } from '@/lib/api';
import { CustomerPastOrder, Coupon } from '@/lib/types';

const fmt = (paise: number) => `₹${(paise / 100).toFixed(2)}`;

export function AccountButton({
  onClick,
  activeOrderCount = 0,
}: {
  onClick: () => void;
  activeOrderCount?: number;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="relative w-9 h-9 rounded-full bg-neutral-100 dark:bg-white/10 text-neutral-700 dark:text-neutral-300 flex items-center justify-center hover:bg-neutral-200 dark:hover:bg-white/15 transition-colors cursor-pointer shrink-0 touch-tactile active:scale-90"
      aria-label="Open Account"
      title="My Account, My Orders & Coupons"
    >
      <User size={17} weight="bold" />
      {activeOrderCount > 0 && (
        <>
          <span className="absolute -top-1 -right-1 w-2.5 h-2.5 bg-amber-500 rounded-full animate-ping" />
          <span className="absolute -top-1 -right-1 w-2.5 h-2.5 bg-amber-500 rounded-full" />
        </>
      )}
    </button>
  );
}

interface CustomerAccountDrawerProps {
  isOpen: boolean;
  onClose: () => void;
  inline?: boolean;
  tableToken?: string;
  tableId?: string;
  tableNumber?: string;
  onApplyCoupon?: (code: string) => void;
  initialTab?: 'active' | 'my-orders' | 'coupons';
}

export function CustomerAccountDrawer({
  isOpen,
  onClose,
  inline = false,
  tableId,
  onApplyCoupon,
  initialTab = 'active',
}: CustomerAccountDrawerProps) {
  const [phone, setPhone] = useState('');
  const [name, setName] = useState('');
  const [isEditingPhone, setIsEditingPhone] = useState(false);
  const [phoneInput, setPhoneInput] = useState('');
  const [nameInput, setNameInput] = useState('');
  const [lookupLoading, setLookupLoading] = useState(false);
  const [lookupMessage, setLookupMessage] = useState('');

  const [pastOrders, setPastOrders] = useState<CustomerPastOrder[]>([]);
  const [loadingOrders, setLoadingOrders] = useState(false);
  const [coupons, setCoupons] = useState<Coupon[]>([]);
  const [loadingCoupons, setLoadingCoupons] = useState(false);
  const [loyaltyData, setLoyaltyData] = useState<{
    loyalty_points?: number;
    visit_count: number;
    lifetime_visits?: number;
    next_milestone_visits?: number;
    target_visits: number;
    milestone_unlocked: boolean;
    eligible_coupon_code: string;
    reward_title: string;
    reward_description: string;
    loyalty_tier?: string;
  } | null>(null);

  const [copiedCode, setCopiedCode] = useState<string | null>(null);
  const [selectedReceipt, setSelectedReceipt] = useState<CustomerPastOrder | null>(null);

  // Lazy-loading state for My Orders (initial 5, load more on scroll)
  const [visibleCompletedCount, setVisibleCompletedCount] = useState(5);
  const [hasMoreOrders, setHasMoreOrders] = useState(false);
  const [loadingMoreOrders, setLoadingMoreOrders] = useState(false);
  const loadMoreSentinelRef = useRef<HTMLDivElement | null>(null);

  // Active tab inside drawer: 'active' (priority), 'my-orders', 'coupons'
  const [activeTab, setActiveTab] = useState<'active' | 'my-orders' | 'coupons'>(initialTab);

  // Sync tab when initialTab prop changes
  useEffect(() => {
    if (initialTab) {
      setActiveTab(initialTab);
    }
  }, [initialTab]);

  // Load stored customer details on mount
  useEffect(() => {
    try {
      const savedPhone = localStorage.getItem('customer_phone') || '';
      const savedName = localStorage.getItem('customer_name') || '';
      if (savedPhone) {
        setPhone(savedPhone);
        setPhoneInput(savedPhone);
      }
      if (savedName) {
        setName(savedName);
        setNameInput(savedName);
      }
    } catch {}
  }, []);

  // Fetch orders, customer-held coupons, and loyalty when drawer opens or phone changes
  useEffect(() => {
    if (!isOpen) return;

    const currentPhone = phone || (typeof window !== 'undefined' ? localStorage.getItem('customer_phone') || '' : '');
    if (currentPhone && currentPhone.length >= 10) {
      setPhone(currentPhone);
      if (phoneSignInEnabled && !dinerHeaders(currentPhone).Authorization) setIsEditingPhone(true);
      refreshCustomerData(currentPhone);
    } else {
      setIsEditingPhone(true);
      setCoupons([]);
    }
  }, [isOpen, phone]);

  const inFlightRefreshRef = useRef<string | null>(null);
  const refreshCustomerData = async (userPhone: string) => {
    const clean = userPhone.replace(/\D/g, '');
    if (clean.length < 10 || inFlightRefreshRef.current === clean) return;
    inFlightRefreshRef.current = clean;

    setLoadingOrders(true);
    setLoadingCoupons(true);
    setVisibleCompletedCount(5);

    try {
      const [ordersRes, summaryRes, loyaltyRes, couponsRes] = await Promise.all([
        getCustomerOrders(clean, tableId, { limit: 5, offset: 0 }),
        getCustomerSummary(clean),
        getCustomerLoyalty(clean),
        getCoupons(clean),
      ]);

      if (ordersRes?.data && Array.isArray(ordersRes.data)) {
        setPastOrders(ordersRes.data);
        setHasMoreOrders(ordersRes.data.length === 5);
      } else {
        setPastOrders([]);
        setHasMoreOrders(false);
      }

      const resolvedLoyalty = loyaltyRes || summaryRes.loyalty;
      setLoyaltyData(resolvedLoyalty);
      if (resolvedLoyalty?.name && !name) {
        setName(resolvedLoyalty.name);
        setNameInput(resolvedLoyalty.name);
        try {
          localStorage.setItem('customer_name', resolvedLoyalty.name);
        } catch {}
      }

      const rawCoupons = (couponsRes?.data && Array.isArray(couponsRes.data) && couponsRes.data.length > 0)
        ? couponsRes.data
        : summaryRes.coupons;
      setCoupons(rawCoupons.filter((c: Coupon) => c.is_active));
    } catch {
      setPastOrders([]);
      setHasMoreOrders(false);
      setCoupons([]);
    } finally {
      inFlightRefreshRef.current = null;
      setLoadingOrders(false);
      setLoadingCoupons(false);
    }
  };

  const loadMoreOrders = async () => {
    if (loadingMoreOrders) return;
    if (visibleCompletedCount < completedOrders.length) {
      setVisibleCompletedCount((c) => c + 5);
      return;
    }
    if (!hasMoreOrders || phone.length < 10) return;
    setLoadingMoreOrders(true);
    try {
      const res = await getCustomerOrders(phone, tableId, { limit: 5, offset: pastOrders.length });
      const incoming: CustomerPastOrder[] = Array.isArray(res?.data) ? res.data : [];
      if (incoming.length > 0) {
        setPastOrders((prev) => {
          const seen = new Set(prev.map((o) => o.id || o.order?.id));
          const merged = [...prev];
          for (const item of incoming) {
            const id = item.id || item.order?.id;
            if (!id || !seen.has(id)) merged.push(item);
          }
          return merged;
        });
        setVisibleCompletedCount((c) => c + incoming.length);
      }
      setHasMoreOrders(incoming.length === 5);
    } finally {
      setLoadingMoreOrders(false);
    }
  };

  const lookupVersion = useRef(0);
  const handlePhoneInputChange = (value: string) => {
    const number = value.replace(/\D/g, '').slice(0, 10);
    const version = ++lookupVersion.current;
    setPhoneInput(number);
    const localName = number === localStorage.getItem('customer_phone') ? localStorage.getItem('customer_name') || '' : '';
    setNameInput(localName);
    setLookupMessage('');
    if (number.length === 10) {
      setLookupLoading(true);
      void lookupCustomerName(number)
        .then((foundName) => {
          if (version !== lookupVersion.current) return;
          if (foundName) {
            setNameInput(foundName);
            setLookupMessage(`Welcome back, ${foundName}!`);
          }
        })
        .finally(() => {
          if (version === lookupVersion.current) setLookupLoading(false);
        });
    } else {
      setLookupLoading(false);
    }
  };

  const handleSaveProfile = async () => {
    const clean = phoneInput.replace(/\D/g, '');
    const trimmedName = nameInput.trim();
    if (clean.length !== 10 || lookupLoading) return;
    setLookupLoading(true);
    try {
      if (trimmedName) {
        await updateCustomerProfile(clean, trimmedName);
      }
    } catch {
      // Best-effort profile sync; local device session still proceeds
    } finally {
      setLookupLoading(false);
    }
    setPhone(clean);
    setName(trimmedName);
    setIsEditingPhone(false);

    try {
      localStorage.setItem('customer_phone', clean);
      localStorage.setItem('customer_name', trimmedName);
    } catch {}
  };

  const handleSignOut = () => {
    clearDinerSession();
    try {
      localStorage.removeItem('customer_phone');
      localStorage.removeItem('customer_name');
    } catch {}
    setPhone('');
    setName('');
    setPhoneInput('');
    setNameInput('');
    setPastOrders([]);
    setCoupons([]);
    setLoyaltyData(null);
    setIsEditingPhone(true);
  };

  const copyToClipboard = (code: string) => {
    navigator.clipboard?.writeText(code);
    setCopiedCode(code);
    setTimeout(() => setCopiedCode(null), 2500);
  };

  // Sort orders descending (newest first)
  const sortedOrders = useMemo(() => {
    return [...pastOrders].sort((a, b) => {
      const timeA = new Date(a.created_at || a.order?.created_at || 0).getTime();
      const timeB = new Date(b.created_at || b.order?.created_at || 0).getTime();
      return timeB - timeA;
    });
  }, [pastOrders]);

  // Separate active kitchen orders from completed/delivered orders
  const { activeOrders, completedOrders } = useMemo(() => {
    const active: CustomerPastOrder[] = [];
    const completed: CustomerPastOrder[] = [];

    for (const po of sortedOrders) {
      const st = (po.status || po.order?.status || '').toLowerCase();
      if (
        ['placed', 'confirmed', 'accepted', 'in_preparation', 'preparing', 'cooking', 'ready', 'pending'].includes(st)
      ) {
        active.push(po);
      } else {
        completed.push(po);
      }
    }
    return { activeOrders: active, completedOrders: completed };
  }, [sortedOrders]);

  // Automatic priority tab selection: default to 'active' if active orders exist
  useEffect(() => {
    if (isOpen && !initialTab) {
      if (activeOrders.length > 0) {
        setActiveTab('active');
      } else if (completedOrders.length > 0) {
        setActiveTab('my-orders');
      }
    }
  }, [isOpen, activeOrders.length, completedOrders.length, initialTab]);

  // Calculate coupons held specifically by this customer account
  const customerHeldCoupons = useMemo(() => {
    const list: {
      code: string;
      title: string;
      description?: string;
      discountText: string;
      minOrderText?: string;
      isMilestone?: boolean;
    }[] = [];

    // 1. Customer Loyalty Milestone Reward (if unlocked)
    if (loyaltyData?.milestone_unlocked) {
      list.push({
        code: loyaltyData.eligible_coupon_code || 'VISIT7FREE',
        title: loyaltyData.reward_title || '7th Visit Celebration Reward',
        description: loyaltyData.reward_description || '50% OFF your bill (up to ₹500) celebration reward',
        discountText: '50% OFF',
        isMilestone: true,
      });
    }

    // 2. Explicitly assigned coupons for this customer account
    for (const c of coupons) {
      // Avoid duplicate if milestone code is already added
      if (list.some((item) => item.code.toUpperCase() === c.code.toUpperCase())) continue;

      const isPercentage = c.discount_type === 'PERCENTAGE';
      const discountText = isPercentage
        ? `${c.discount_value}% OFF`
        : `₹${(c.discount_value / 100).toFixed(0)} FLAT OFF`;

      list.push({
        code: c.code,
        title: c.title || c.code,
        description: c.description || 'Special exclusive coupon assigned to your account',
        discountText,
        minOrderText: c.min_order_amount_paise ? fmt(c.min_order_amount_paise) : undefined,
      });
    }

    return list;
  }, [loyaltyData, coupons]);

  // Lazy-loaded slice for My Orders (initial 5, loads more on scroll)
  const visibleCompletedOrders = useMemo(() => {
    return completedOrders.slice(0, visibleCompletedCount);
  }, [completedOrders, visibleCompletedCount]);

  const canLoadMoreOrders = visibleCompletedCount < completedOrders.length || hasMoreOrders;

  useEffect(() => {
    if (activeTab !== 'my-orders' || !canLoadMoreOrders) return;
    const node = loadMoreSentinelRef.current;
    if (!node || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          void loadMoreOrders();
        }
      },
      { rootMargin: '120px' },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [activeTab, canLoadMoreOrders, loadingMoreOrders, visibleCompletedCount, completedOrders.length, pastOrders.length, phone]);

  if (!isOpen && !inline) return null;

  const panel = (
      <div
        className={
          inline
            ? 'w-full flex flex-col text-neutral-900 dark:text-neutral-100 animate-fade-in'
            : 'w-full max-w-md bg-white dark:bg-[#16181e] h-full shadow-2xl flex flex-col text-neutral-900 dark:text-neutral-100 overflow-hidden animate-slide-left border-l border-neutral-200/80 dark:border-white/10'
        }
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top App Bar Header */}
        <header
          className={
            inline
              ? 'pb-4 flex items-center justify-between gap-3'
              : 'px-4 sm:px-5 py-3.5 sm:py-4 border-b border-neutral-200/70 dark:border-white/10 flex items-center justify-between gap-3 bg-white/85 dark:bg-[#16181e]/85 backdrop-blur-xl sticky top-0 z-20'
          }
        >
          <div className="flex items-center gap-3 min-w-0 flex-1">
            <div className="w-10 h-10 shrink-0 rounded-2xl bg-gradient-to-br from-amber-500 via-orange-500 to-[#c21807] text-white flex items-center justify-center font-black text-sm shadow-sm ring-1 ring-black/5 dark:ring-white/10">
              {name ? name.slice(0, 2).toUpperCase() : <User size={18} weight="bold" />}
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 min-w-0">
                <h2 className="font-extrabold text-base sm:text-[15px] text-neutral-900 dark:text-neutral-100 truncate">
                  {name || 'Guest Diner'}
                </h2>
              </div>
              <div className="flex flex-wrap items-center gap-1.5 mt-0.5">
                <p className="text-xs text-neutral-500 dark:text-neutral-400 font-mono tabular-nums truncate">
                  {phone ? `+91 ${phone}` : 'Account & Orders'}
                </p>
                {loyaltyData && (
                  <span className="inline-flex items-center gap-1 text-[11px] font-bold px-2 py-0.5 rounded-full bg-amber-50 dark:bg-amber-950/50 text-amber-800 dark:text-amber-300 border border-amber-200/70 dark:border-amber-800/40 tabular-nums">
                    {loyaltyData.loyalty_points ?? 0} pts
                  </span>
                )}
                {loyaltyData && (loyaltyData.loyalty_points ?? 0) >= 1000 && (
                  <button
                    type="button"
                    onClick={async () => {
                      const key = 'points-claim:' + phone;
                      const id = sessionStorage.getItem(key) || crypto.randomUUID();
                      sessionStorage.setItem(key, id);
                      try {
                        await claimPointsCoupon(phone, id);
                        sessionStorage.removeItem(key);
                        await refreshCustomerData(phone);
                      } catch (error) {
                        window.alert(error instanceof Error ? error.message : 'Reward unavailable');
                      }
                    }}
                    className="inline-flex items-center gap-1 text-[11px] font-extrabold px-2.5 py-0.5 rounded-full bg-[#c21807] hover:bg-[#a91c12] text-white transition-colors cursor-pointer touch-tactile"
                  >
                    Redeem 1,000 pts
                  </button>
                )}
              </div>
            </div>
          </div>
          {!inline && (
            <button
              type="button"
              onClick={onClose}
              className="w-9 h-9 shrink-0 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-700 dark:text-neutral-300 flex items-center justify-center transition-colors cursor-pointer touch-tactile"
              aria-label="Close Account"
            >
              <X size={16} weight="bold" />
            </button>
          )}
        </header>

        {/* Scrollable Body */}
        <div className={inline ? 'space-y-5' : 'flex-1 overflow-y-auto p-4 space-y-4 no-scrollbar'}>
          {/* Profile Details / Mobile Login Form */}
          {(!phone || isEditingPhone) ? (
            <div className={inline ? 'space-y-3.5' : 'bg-neutral-50/90 dark:bg-white/[0.04] border border-neutral-200/80 dark:border-white/10 rounded-3xl p-4 sm:p-5 space-y-3.5'}>
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="w-8 h-8 shrink-0 rounded-xl bg-amber-100 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300 flex items-center justify-center">
                    <Phone size={15} weight="bold" />
                  </span>
                  <span className="text-xs font-black uppercase tracking-wide text-neutral-900 dark:text-neutral-100 truncate">
                    {phone && phoneSignInEnabled && !dinerHeaders(phone).Authorization
                      ? 'Verify Your Mobile Number'
                      : phone
                        ? 'Update Profile'
                        : 'Link Your Mobile Number'}
                  </span>
                </div>
                {phone && (
                  <button
                    type="button"
                    onClick={handleSignOut}
                    className="shrink-0 min-h-[32px] px-2.5 rounded-full text-xs font-bold text-rose-600 dark:text-rose-400 hover:bg-rose-50 dark:hover:bg-rose-950/40 flex items-center gap-1 transition-colors cursor-pointer touch-tactile"
                  >
                    <SignOut size={13} weight="bold" />
                    <span>Log out</span>
                  </button>
                )}
              </div>
              <p className="text-xs leading-relaxed text-neutral-600 dark:text-neutral-400">
                {phoneSignInEnabled ? 'Verify your mobile number to view your loyalty account and coupons.' : 'Save your contact details on this device. You can view orders placed in this tab.'}
              </p>

              <div className="space-y-2.5">
                <div className="flex gap-2">
                  <span className="min-h-[44px] bg-white dark:bg-white/10 border border-neutral-200 dark:border-white/10 rounded-2xl px-3 text-sm font-bold text-neutral-600 dark:text-neutral-300 flex items-center shrink-0 tabular-nums">
                    +91
                  </span>
                  <input
                    type="tel"
                    inputMode="numeric"
                    maxLength={10}
                    value={phoneInput}
                    onChange={(e) => handlePhoneInputChange(e.target.value)}
                    placeholder="10-digit mobile number"
                    className="flex-1 min-w-0 min-h-[44px] bg-white dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-2xl px-3.5 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-neutral-100 font-medium tabular-nums focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807] transition-shadow"
                  />
                </div>

                {lookupLoading && (
                  <div className="text-xs text-amber-600 dark:text-amber-400 flex items-center gap-1.5 px-1">
                    <span className="w-3 h-3 border-2 border-amber-600 border-t-transparent rounded-full animate-spin" />
                    <span>Please wait…</span>
                  </div>
                )}
                {lookupMessage && !lookupLoading && (
                  <p className="text-xs font-bold text-emerald-600 dark:text-emerald-400 px-1">
                    {lookupMessage}
                  </p>
                )}

                <div>
                  <input
                    type="text"
                    value={nameInput}
                    onChange={(e) => setNameInput(e.target.value)}
                    placeholder="Your Name (e.g. Rahul Sharma)"
                    className="w-full min-h-[44px] bg-white dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-2xl px-3.5 py-2.5 text-base sm:text-sm text-neutral-900 dark:text-neutral-100 font-medium focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807] transition-shadow"
                  />
                </div>

                <button
                  type="button"
                  disabled={lookupLoading || phoneInput.length !== 10}
                  onClick={handleSaveProfile}
                  className="w-full min-h-[46px] bg-[#c21807] hover:bg-[#a91c12] disabled:opacity-50 text-white text-sm font-extrabold py-2.5 px-4 rounded-2xl transition-all cursor-pointer shadow-sm flex items-center justify-center gap-2 touch-tactile"
                >
                  <span>Save details</span>
                  <ArrowRight size={15} weight="bold" />
                </button>
              </div>
            </div>
          ) : (
            <div className={inline ? 'space-y-4' : 'bg-neutral-50 dark:bg-white/5 border border-neutral-200/80 dark:border-white/10 rounded-3xl p-3.5 space-y-3'}>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="inline-flex items-center gap-1.5 text-xs font-extrabold text-emerald-700 dark:text-emerald-400">
                  <CheckCircle size={15} weight="fill" />
                  <span>{phoneSignInEnabled ? 'Verified Diner' : 'Saved on Device'}</span>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => refreshCustomerData(phone)}
                    disabled={loadingOrders || loadingCoupons}
                    className="min-h-[34px] px-2.5 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-700 dark:text-neutral-200 text-xs font-bold flex items-center gap-1 cursor-pointer transition-colors disabled:opacity-50 touch-tactile"
                    aria-label="Refresh account"
                  >
                    <ArrowsClockwise size={13} weight="bold" className={loadingOrders || loadingCoupons ? 'animate-spin' : ''} />
                    <span>Refresh</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setPhoneInput(phone);
                      setNameInput(name);
                      setIsEditingPhone(true);
                    }}
                    className="min-h-[34px] px-2.5 rounded-full bg-amber-50 dark:bg-amber-950/50 hover:bg-amber-100 dark:hover:bg-amber-900/60 text-amber-800 dark:text-amber-300 text-xs font-bold flex items-center gap-1 cursor-pointer transition-colors touch-tactile"
                  >
                    <PencilSimple size={13} weight="bold" />
                    <span>Edit</span>
                  </button>
                  <button
                    type="button"
                    onClick={handleSignOut}
                    className="min-h-[34px] px-2.5 rounded-full bg-rose-50 dark:bg-rose-950/40 hover:bg-rose-100 dark:hover:bg-rose-900/50 text-rose-600 dark:text-rose-400 text-xs font-bold flex items-center gap-1 cursor-pointer transition-colors touch-tactile"
                  >
                    <SignOut size={13} weight="bold" />
                    <span>Log out</span>
                  </button>
                </div>
              </div>

              {/* Loyalty Progress */}
              {loyaltyData ? (
                <div className="bg-gradient-to-r from-amber-500/10 via-orange-500/10 to-amber-500/10 dark:from-amber-950/40 dark:to-orange-950/30 rounded-2xl p-3.5 border border-amber-300/50 dark:border-amber-700/40 space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <Sparkle size={16} weight="fill" className="text-amber-500 shrink-0" />
                      <span className="text-xs font-black text-amber-900 dark:text-amber-200 truncate">
                        {loyaltyData.reward_title || '7-Visit Loyalty Reward'}
                      </span>
                    </div>
                    <span className="shrink-0 text-[11px] font-black text-amber-800 dark:text-amber-300 bg-amber-100 dark:bg-amber-900/60 px-2.5 py-0.5 rounded-full tabular-nums">
                      {loyaltyData.visit_count || 0} / {loyaltyData.target_visits || 7} Visits
                    </span>
                  </div>
                  <div className="w-full bg-neutral-200 dark:bg-white/10 h-1.5 rounded-full overflow-hidden">
                    <div
                      className="bg-gradient-to-r from-amber-500 to-orange-500 h-full rounded-full transition-all duration-500"
                      style={{
                        width: `${Math.min(100, Math.round(((loyaltyData.visit_count || 0) / (loyaltyData.target_visits || 7)) * 100))}%`,
                      }}
                    />
                  </div>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-amber-800/85 dark:text-amber-300/85 leading-relaxed">
                    <span>
                      {loyaltyData.milestone_unlocked
                        ? 'Milestone reward unlocked!'
                        : `${Math.max(0, (loyaltyData.target_visits || 7) - (loyaltyData.visit_count || 0))} more visits to reach ${loyaltyData.next_milestone_visits || loyaltyData.target_visits || 7} visits.`}
                    </span>
                    <span className="shrink-0 font-bold tabular-nums">
                      Total: {loyaltyData.lifetime_visits ?? loyaltyData.visit_count ?? 0}
                    </span>
                  </div>
                  {loyaltyData.milestone_unlocked && (
                    <button
                      type="button"
                      onClick={() => {
                        const code = loyaltyData.eligible_coupon_code || 'VISIT7FREE';
                        if (onApplyCoupon) {
                          onApplyCoupon(code);
                          onClose();
                        } else {
                          setActiveTab('coupons');
                        }
                      }}
                      className="w-full min-h-[38px] mt-1 rounded-xl bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-extrabold flex items-center justify-center gap-1.5 cursor-pointer shadow-xs transition-colors touch-tactile"
                    >
                      <Ticket size={14} weight="fill" />
                      <span>Redeem Milestone Coupon ({loyaltyData.eligible_coupon_code || 'VISIT7FREE'})</span>
                    </button>
                  )}
                </div>
              ) : phoneSignInEnabled ? (
                <div className="flex items-center justify-between gap-2 py-2 text-xs text-neutral-500 dark:text-neutral-400">
                  <span>Loyalty progress unavailable right now.</span>
                  <button
                    type="button"
                    onClick={() => refreshCustomerData(phone)}
                    className="text-xs font-bold text-[#c21807] dark:text-orange-400 hover:underline cursor-pointer shrink-0"
                  >
                    Retry
                  </button>
                </div>
              ) : null}
            </div>
          )}

          {/* Tab Navigation: Active Orders (Priority), My Orders, My Coupons */}
          <div className="grid grid-cols-3 gap-1 p-1 bg-neutral-100/90 dark:bg-white/[0.06] rounded-2xl border border-neutral-200/60 dark:border-white/10">
            <button
              type="button"
              onClick={() => setActiveTab('active')}
              className={`min-h-[40px] py-2 px-2 rounded-xl text-xs font-extrabold transition-all cursor-pointer flex items-center justify-center gap-1.5 min-w-0 touch-tactile ${
                activeTab === 'active'
                  ? 'bg-white dark:bg-[#23262f] text-neutral-900 dark:text-white shadow-xs'
                  : 'text-neutral-600 dark:text-neutral-400 hover:text-neutral-900 dark:hover:text-neutral-100'
              }`}
            >
              <Fire
                size={14}
                weight="fill"
                className={
                  activeTab === 'active'
                    ? `shrink-0 text-amber-500 ${activeOrders.length > 0 ? 'animate-pulse' : ''}`
                    : 'shrink-0 opacity-75'
                }
              />
              <span className="truncate tabular-nums">Active{activeOrders.length > 0 ? ` (${activeOrders.length})` : ''}</span>
            </button>

            <button
              type="button"
              onClick={() => setActiveTab('my-orders')}
              className={`min-h-[40px] py-2 px-2 rounded-xl text-xs font-extrabold transition-all cursor-pointer flex items-center justify-center gap-1.5 min-w-0 touch-tactile ${
                activeTab === 'my-orders'
                  ? 'bg-white dark:bg-[#23262f] text-neutral-900 dark:text-white shadow-xs'
                  : 'text-neutral-600 dark:text-neutral-400 hover:text-neutral-900 dark:hover:text-neutral-100'
              }`}
            >
              <Receipt size={14} weight="fill" className={activeTab === 'my-orders' ? 'shrink-0 text-[#c21807] dark:text-orange-400' : 'shrink-0 opacity-75'} />
              <span className="truncate tabular-nums">My Orders{completedOrders.length > 0 ? ` (${completedOrders.length})` : ''}</span>
            </button>

            <button
              type="button"
              onClick={() => setActiveTab('coupons')}
              className={`min-h-[40px] py-2 px-2 rounded-xl text-xs font-extrabold transition-all cursor-pointer flex items-center justify-center gap-1.5 min-w-0 touch-tactile ${
                activeTab === 'coupons'
                  ? 'bg-white dark:bg-[#23262f] text-neutral-900 dark:text-white shadow-xs'
                  : 'text-neutral-600 dark:text-neutral-400 hover:text-neutral-900 dark:hover:text-neutral-100'
              }`}
            >
              <Ticket size={14} weight="fill" className={activeTab === 'coupons' ? 'shrink-0 text-emerald-600 dark:text-emerald-400' : 'shrink-0 opacity-75'} />
              <span className="truncate tabular-nums">Coupons{customerHeldCoupons.length > 0 ? ` (${customerHeldCoupons.length})` : ''}</span>
            </button>
          </div>

          {/* TAB 1: ACTIVE LIVE ORDERS (Priority View) */}
          {activeTab === 'active' && (
            <section className="space-y-3">
              <div className="flex items-center justify-between px-1">
                <div className="flex items-center gap-1.5 text-xs font-black font-display text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                  <ChefHat size={16} weight="bold" className="text-amber-500" />
                  <span>Active Kitchen Orders ({activeOrders.length})</span>
                </div>
                {activeOrders.length > 0 && (
                  <span className="text-[10px] font-black bg-amber-500/20 text-amber-700 dark:text-amber-300 border border-amber-500/40 px-2 py-0.5 rounded-full animate-pulse flex items-center gap-1">
                    <span className="w-1.5 h-1.5 rounded-full bg-amber-500 animate-ping" />
                    Live in Kitchen
                  </span>
                )}
              </div>

              {activeOrders.length > 0 ? (
                <div className="space-y-3">
                  {activeOrders.map((po, idx) => {
                    const orderId = po.id || po.order?.id || idx;
                    const orderNum = po.order_number || po.order?.order_number || 'ORD';
                    const orderTotal = po.total_amount_paise ?? po.order?.total_amount_paise ?? 0;
                    const orderStatus = po.status || po.order?.status || 'preparing';
                    const orderItems = po.items || [];
                    const orderDate = new Date(po.created_at || po.order?.created_at || Date.now());

                    return (
                      <div
                        key={orderId}
                        onClick={() => setSelectedReceipt(po)}
                        className="bg-white dark:bg-[#16181e] rounded-3xl p-4 border-2 border-amber-400/90 dark:border-amber-500/60 shadow-lg shadow-amber-500/5 hover:border-amber-500 transition-all cursor-pointer space-y-3 relative overflow-hidden"
                      >
                        <div className="flex items-center justify-between">
                          <div className="flex items-center gap-2">
                            <span className="w-2.5 h-2.5 rounded-full bg-amber-500 animate-ping" />
                            <span className="font-extrabold text-xs text-amber-800 dark:text-amber-300 capitalize">
                              {orderStatus} in Kitchen
                            </span>
                          </div>
                          <span className="text-xs font-black text-neutral-900 dark:text-neutral-100 tabular-nums">
                            {fmt(orderTotal)}
                          </span>
                        </div>

                        <div className="text-[11px] text-neutral-500 dark:text-neutral-400 flex items-center justify-between">
                          <span>Order #{orderNum}</span>
                          <span className="flex items-center gap-1">
                            <Clock size={12} weight="bold" />
                            {orderDate.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
                          </span>
                        </div>

                        {/* Dish preview list */}
                        <div className="space-y-1 pt-1 border-t border-neutral-100 dark:border-white/5">
                          {orderItems.map((pi) => (
                            <div key={pi.id} className="flex items-center justify-between text-xs">
                              <span className="text-neutral-800 dark:text-neutral-200 font-medium">
                                <strong className="font-bold">{pi.quantity}×</strong> {pi.item_name}
                              </span>
                              <span className="text-neutral-500 dark:text-neutral-400 text-[11px] tabular-nums">
                                {fmt(pi.unit_price_paise * pi.quantity)}
                              </span>
                            </div>
                          ))}
                        </div>

                        <div className="pt-2 flex items-center justify-between text-xs text-amber-700 dark:text-amber-400 font-bold">
                          <span className="text-[10px] text-neutral-400">Tap to inspect bill breakdown</span>
                          <span className="inline-flex items-center gap-1 hover:underline">
                            <Receipt size={13} weight="bold" />
                            <span>View Bill</span>
                          </span>
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div className={inline ? 'py-8 px-4 text-center space-y-2.5' : 'bg-neutral-50/70 dark:bg-white/[0.03] rounded-3xl p-6 sm:p-7 text-center border border-dashed border-neutral-200 dark:border-white/10 space-y-2.5'}>
                  <div className="w-12 h-12 rounded-2xl bg-amber-100/90 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 flex items-center justify-center mx-auto">
                    <ChefHat size={22} weight="bold" />
                  </div>
                  <div className="space-y-1">
                    <p className="text-sm font-extrabold text-neutral-900 dark:text-neutral-100">
                      No Active Kitchen Orders
                    </p>
                    <p className="text-xs text-neutral-500 dark:text-neutral-400 max-w-xs mx-auto leading-relaxed">
                      Orders currently cooking or being served will show live here in top priority.
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                    <button
                      type="button"
                      onClick={onClose}
                      className="min-h-[40px] px-4 py-2 rounded-2xl bg-[#c21807] hover:bg-[#a91c12] text-white text-xs font-extrabold inline-flex items-center gap-1.5 cursor-pointer shadow-xs touch-tactile"
                    >
                      <span>Make an Order</span>
                      <ArrowRight size={14} weight="bold" />
                    </button>
                    {completedOrders.length > 0 && (
                      <button
                        type="button"
                        onClick={() => setActiveTab('my-orders')}
                        className="min-h-[40px] px-3.5 py-2 rounded-2xl bg-[#c21807]/5 dark:bg-orange-400/10 text-xs font-bold text-[#c21807] dark:text-orange-400 hover:underline inline-flex items-center gap-1.5 cursor-pointer touch-tactile"
                      >
                        <span>View past orders</span>
                      </button>
                    )}
                  </div>
                </div>
              )}
            </section>
          )}

          {/* TAB 2: MY ORDERS (All Completed Orders Shown Here) */}
          {activeTab === 'my-orders' && (
            <section className="space-y-3">
              <div className="flex items-center justify-between px-1">
                <div className="flex items-center gap-1.5 text-xs font-black font-display text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                  <Receipt size={16} weight="bold" className="text-neutral-700 dark:text-neutral-300" />
                  <span>My Orders ({completedOrders.length})</span>
                </div>
                {completedOrders.length > 0 && (
                  <span className="text-[10px] text-neutral-400 font-mono tabular-nums">
                    Showing {visibleCompletedOrders.length}{hasMoreOrders ? '+' : ` of ${completedOrders.length}`}
                  </span>
                )}
              </div>

              {loadingOrders ? (
                <div className="p-6 text-center text-xs text-neutral-400 flex items-center justify-center gap-2 bg-neutral-50 dark:bg-white/5 rounded-2xl">
                  <span className="w-3.5 h-3.5 border-2 border-neutral-400 border-t-transparent rounded-full animate-spin" />
                  <span>Fetching your orders...</span>
                </div>
              ) : completedOrders.length > 0 ? (
                <div className="space-y-3">
                  {visibleCompletedOrders.map((po, idx) => {
                    const orderId = po.id || po.order?.id || idx;
                    const orderNum = po.order_number || po.order?.order_number || 'ORD';
                    const orderTotal = po.total_amount_paise ?? po.order?.total_amount_paise ?? 0;
                    const orderDate = new Date(po.created_at || po.order?.created_at || Date.now());
                    const orderItems = po.items || [];

                    return (
                      <div
                        key={orderId}
                        onClick={() => setSelectedReceipt(po)}
                        className="bg-white dark:bg-[#16181e] rounded-2xl p-3.5 border border-neutral-200/80 dark:border-white/10 shadow-xs hover:border-neutral-300 dark:hover:border-white/20 transition-all cursor-pointer space-y-2.5"
                      >
                        <div className="flex items-center justify-between">
                          <div className="flex items-center gap-2">
                            <CheckCircle size={14} weight="fill" className="text-emerald-500" />
                            <span className="font-extrabold text-xs text-neutral-900 dark:text-neutral-100">
                              Completed &amp; Settled
                            </span>
                          </div>
                          <span className="text-xs font-black text-neutral-900 dark:text-neutral-100 tabular-nums">
                            {fmt(orderTotal)}
                          </span>
                        </div>

                        <div className="text-[10px] text-neutral-400 flex items-center justify-between font-mono">
                          <span>#{orderNum}</span>
                          <span>
                            {orderDate.toLocaleDateString('en-IN', {
                              day: 'numeric',
                              month: 'short',
                              year: 'numeric',
                            })}{' '}
                            • {orderDate.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
                          </span>
                        </div>

                        <div className="space-y-1 text-xs pt-1 border-t border-neutral-100 dark:border-white/5">
                          {orderItems.slice(0, 3).map((pi) => (
                            <div key={pi.id} className="flex items-center justify-between text-neutral-600 dark:text-neutral-400">
                              <span className="truncate">
                                <strong className="font-bold text-neutral-800 dark:text-neutral-200">{pi.quantity}×</strong> {pi.item_name}
                              </span>
                              <span className="text-[11px] tabular-nums shrink-0 ml-2">
                                {fmt(pi.unit_price_paise * pi.quantity)}
                              </span>
                            </div>
                          ))}
                          {orderItems.length > 3 && (
                            <div className="text-[10px] text-neutral-400 font-medium">
                              +{orderItems.length - 3} more items...
                            </div>
                          )}
                        </div>

                        <div className="pt-2 flex items-center justify-between text-xs border-t border-neutral-100 dark:border-white/5">
                          <span className="text-[10px] text-neutral-400">Tap to see invoice breakdown</span>
                          <span className="text-[11px] font-bold text-[#c21807] dark:text-orange-400 inline-flex items-center gap-1 hover:underline">
                            <Receipt size={12} weight="bold" />
                            <span>View Bill</span>
                          </span>
                        </div>
                      </div>
                    );
                  })}

                  {/* Scroll Sentinel for Lazy Loading More Orders */}
                  {canLoadMoreOrders && (
                    <div ref={loadMoreSentinelRef} className="pt-2 flex items-center justify-center">
                      <button
                        type="button"
                        disabled={loadingMoreOrders}
                        onClick={() => void loadMoreOrders()}
                        className="min-h-[38px] px-4 py-2 rounded-full border border-neutral-200 dark:border-white/10 bg-white dark:bg-white/5 text-neutral-700 dark:text-neutral-300 text-xs font-bold hover:bg-neutral-50 dark:hover:bg-white/10 transition-colors flex items-center gap-2 cursor-pointer disabled:opacity-50 touch-tactile"
                      >
                        {loadingMoreOrders ? (
                          <>
                            <span className="w-3 h-3 border-2 border-neutral-400 border-t-transparent rounded-full animate-spin" />
                            <span>Loading older orders...</span>
                          </>
                        ) : (
                          <span>Load older orders</span>
                        )}
                      </button>
                    </div>
                  )}
                </div>
              ) : (
                <div className="bg-neutral-50 dark:bg-white/5 rounded-3xl p-6 text-center border border-neutral-200/60 dark:border-white/5 space-y-2">
                  <div className="w-10 h-10 rounded-full bg-neutral-200/60 dark:bg-white/10 text-neutral-600 dark:text-neutral-400 flex items-center justify-center mx-auto">
                    <Receipt size={20} weight="bold" />
                  </div>
                  <p className="text-xs font-extrabold text-neutral-800 dark:text-neutral-200">
                    No Completed Orders
                  </p>
                  <p className="text-[11px] text-neutral-500 dark:text-neutral-400 max-w-xs mx-auto">
                    All completed and settled dining orders will be archived safely here in My Orders.
                  </p>
                </div>
              )}
            </section>
          )}

          {/* TAB 3: COUPONS (ONLY SHOW COUPONS HELD BY CUSTOMER ACCOUNT) */}
          {activeTab === 'coupons' && (
            <section className="space-y-3">
              <div className="flex items-center justify-between px-1">
                <div className="flex items-center gap-1.5 text-xs font-black font-display text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                  <Ticket size={16} weight="bold" className="text-emerald-500" />
                  <span>My Held Coupons ({customerHeldCoupons.length})</span>
                </div>
                {customerHeldCoupons.length > 0 && (
                  <span className="text-[10px] text-neutral-400">Tap to copy code</span>
                )}
              </div>

              {loadingCoupons ? (
                <div className="p-6 text-center text-xs text-neutral-400 flex items-center justify-center gap-2 bg-neutral-50 dark:bg-white/5 rounded-2xl">
                  <span className="w-3.5 h-3.5 border-2 border-neutral-400 border-t-transparent rounded-full animate-spin" />
                  <span>Checking your account coupons...</span>
                </div>
              ) : customerHeldCoupons.length > 0 ? (
                <div className="space-y-2.5">
                  {customerHeldCoupons.map((coupon) => (
                    <div
                      key={coupon.code}
                      className={`rounded-2xl p-3 flex items-center justify-between gap-3 shadow-xs border transition-colors ${
                        coupon.isMilestone
                          ? 'bg-gradient-to-r from-amber-500/10 via-orange-500/10 to-emerald-500/10 border-amber-400 dark:border-amber-600'
                          : 'bg-white dark:bg-[#16181e] border-dashed border-emerald-300 dark:border-emerald-700/60 hover:border-emerald-500'
                      }`}
                    >
                      <div className="min-w-0 space-y-0.5">
                        <div className="flex items-center gap-2">
                          <span className="font-mono font-black text-xs text-emerald-700 dark:text-emerald-400 bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 rounded-lg border border-emerald-200 dark:border-emerald-800/40">
                            {coupon.code}
                          </span>
                          <span className="text-[11px] font-extrabold text-neutral-900 dark:text-neutral-100">
                            {coupon.discountText}
                          </span>
                        </div>
                        <p className="text-[10px] text-neutral-500 dark:text-neutral-400 truncate">
                          {coupon.title} • {coupon.description}
                        </p>
                        {coupon.minOrderText ? (
                          <p className="text-[9px] text-neutral-400">
                            Min order: {coupon.minOrderText}
                          </p>
                        ) : null}
                      </div>

                      <div className="flex flex-col gap-1 shrink-0">
                        <button
                          type="button"
                          onClick={() => copyToClipboard(coupon.code)}
                          className="px-2.5 py-1.5 rounded-xl bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-bold transition-all flex items-center gap-1 cursor-pointer shadow-xs active:scale-95"
                        >
                          {copiedCode === coupon.code ? (
                            <>
                              <Check size={12} weight="bold" />
                              <span>Copied</span>
                            </>
                          ) : (
                            <>
                              <Copy size={12} weight="bold" />
                              <span>Copy</span>
                            </>
                          )}
                        </button>
                        {onApplyCoupon && (
                          <button
                            type="button"
                            onClick={() => {
                              onApplyCoupon(coupon.code);
                              onClose();
                            }}
                            className="text-[9px] font-bold text-emerald-700 dark:text-emerald-400 hover:underline text-center cursor-pointer"
                          >
                            Apply
                          </button>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              ) : (
                <div className="bg-neutral-50 dark:bg-white/5 rounded-3xl p-6 text-center border border-neutral-200/60 dark:border-white/5 space-y-2">
                  <div className="w-10 h-10 rounded-full bg-emerald-50 dark:bg-white/10 text-emerald-600 dark:text-emerald-400 flex items-center justify-center mx-auto">
                    <Ticket size={20} weight="bold" />
                  </div>
                  <p className="text-xs font-extrabold text-neutral-800 dark:text-neutral-200">
                    No Coupons Held
                  </p>
                  <p className="text-[11px] text-neutral-500 dark:text-neutral-400 max-w-xs mx-auto">
                    Your account does not hold any active coupons right now. Dine with us to unlock milestone loyalty rewards and exclusive promo codes!
                  </p>
                </div>
              )}
            </section>
          )}
        </div>

        {/* Digital Bill Receipt Modal */}
        {selectedReceipt && (
          <div
            className="fixed inset-0 z-60 bg-black/70 backdrop-blur-xs flex items-center justify-center p-4 animate-fade-in"
            onClick={() => setSelectedReceipt(null)}
          >
            <div
              className="w-full max-w-sm bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/80 dark:border-white/10 p-5 shadow-2xl max-h-[85vh] overflow-y-auto no-scrollbar space-y-4 text-neutral-900 dark:text-neutral-100 animate-scale-spring"
              onClick={(e) => e.stopPropagation()}
            >
              {/* Receipt Header */}
              <div className="flex items-center justify-between pb-3 border-b border-neutral-100 dark:border-white/10">
                <div className="flex items-center gap-2">
                  <div className="w-8 h-8 rounded-full bg-orange-100 dark:bg-white/10 text-orange-600 dark:text-orange-400 flex items-center justify-center">
                    <Receipt size={16} weight="bold" />
                  </div>
                  <div>
                    <h3 className="font-black text-sm text-neutral-900 dark:text-neutral-100">
                      Receipt #{selectedReceipt.order_number || selectedReceipt.order?.order_number || 'ORD'}
                    </h3>
                    <p className="text-[10px] text-neutral-400">
                      {new Date(selectedReceipt.created_at || selectedReceipt.order?.created_at || Date.now()).toLocaleString('en-IN', {
                        dateStyle: 'medium',
                        timeStyle: 'short',
                      })}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => setSelectedReceipt(null)}
                  className="w-7 h-7 rounded-full bg-neutral-100 dark:bg-white/10 text-neutral-600 dark:text-neutral-300 flex items-center justify-center cursor-pointer"
                >
                  <X size={15} weight="bold" />
                </button>
              </div>

              {/* Items Breakdown */}
              <div className="space-y-2">
                <div className="text-[10px] font-black uppercase text-neutral-400 tracking-wider">
                  Dishes
                </div>
                <div className="space-y-1.5 divide-y divide-neutral-100 dark:divide-white/5 text-xs">
                  {(selectedReceipt.items || []).map((item) => (
                    <div key={item.id} className="pt-1.5 first:pt-0 flex items-start justify-between gap-2">
                      <div className="flex-1 min-w-0">
                        <div className="font-bold text-neutral-900 dark:text-neutral-100">
                          {item.quantity} × {item.item_name}
                        </div>
                        {item.notes && <div className="text-[10px] text-neutral-400 italic">({item.notes})</div>}
                      </div>
                      <span className="font-extrabold text-neutral-900 dark:text-neutral-100 tabular-nums">
                        {fmt(item.unit_price_paise * item.quantity)}
                      </span>
                    </div>
                  ))}
                </div>
              </div>

              {/* Calculation Totals */}
              <div className="pt-2 border-t border-neutral-100 dark:border-white/10 space-y-1 text-xs">
                <div className="flex justify-between text-neutral-500">
                  <span>Subtotal</span>
                  <span className="tabular-nums font-bold">
                    {fmt(selectedReceipt.subtotal_paise ?? selectedReceipt.order?.subtotal_paise ?? 0)}
                  </span>
                </div>
                {(selectedReceipt.discount_paise ?? selectedReceipt.order?.discount_paise ?? 0) > 0 && (
                  <div className="flex justify-between text-emerald-600 font-bold">
                    <span>Discount</span>
                    <span className="tabular-nums">
                      -{fmt(selectedReceipt.discount_paise ?? selectedReceipt.order?.discount_paise ?? 0)}
                    </span>
                  </div>
                )}
                {(selectedReceipt.tax_paise ?? selectedReceipt.order?.tax_paise ?? 0) > 0 && (
                  <div className="flex justify-between text-neutral-500">
                    <span>Taxes (GST)</span>
                    <span className="tabular-nums font-bold">
                      {fmt(selectedReceipt.tax_paise ?? selectedReceipt.order?.tax_paise ?? 0)}
                    </span>
                  </div>
                )}
                <div className="pt-2 border-t border-neutral-200 dark:border-white/10 flex justify-between font-black text-sm text-neutral-900 dark:text-neutral-100">
                  <span>Grand Total</span>
                  <span className="tabular-nums text-[#c21807] dark:text-orange-400">
                    {fmt(selectedReceipt.total_amount_paise ?? selectedReceipt.order?.total_amount_paise ?? 0)}
                  </span>
                </div>
              </div>

              <button
                type="button"
                onClick={() => setSelectedReceipt(null)}
                className="w-full bg-neutral-900 dark:bg-white text-white dark:text-neutral-900 font-extrabold text-xs py-2.5 rounded-xl cursor-pointer"
              >
                Close Receipt
              </button>
            </div>
          </div>
        )}
      </div>
  );

  if (inline) {
    return panel;
  }

  return (
    <div
      className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex justify-end animate-fade-in"
      onClick={onClose}
    >
      {panel}
    </div>
  );
}
