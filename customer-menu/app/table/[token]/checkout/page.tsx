'use client';

import { watchTable } from "@/lib/table-notifications";
import { useState, useEffect, useMemo, useRef, Suspense } from 'react';
import { useRouter, useParams } from 'next/navigation';
import { useCart } from '@/lib/cart-context';
import { placeOrder, getCustomerOrders, getTable, getCustomerLoyalty, getCoupons } from '@/lib/api';
import type { CustomerPastOrder, TableInfo } from '@/lib/types';
import { ThemeToggle } from '@/components/ThemeToggle';
import { CustomerAccountDrawer, AccountButton } from '@/components/CustomerAccountDrawer';
import { dynaura } from 'dynaura';
import {
  ShoppingCart,
  ArrowLeft,
  ArrowRight,
  Armchair,
  ChefHat,
  Phone,
  WarningCircle,
  PaperPlaneTilt,
  Plus,
  Minus,
  CheckCircle,
  Clock,
  Receipt,
  User,
  X,
  Lock,
  Sparkle,
  Tag,
  Trophy,
} from '@phosphor-icons/react';

const fmt = (paise: number) => `₹${(paise / 100).toFixed(2)}`;

const normalizePhone10 = (raw: string): string => {
  const digits = raw.replace(/\D/g, '');
  if (digits.length === 12 && digits.startsWith('91')) return digits.slice(2);
  if (digits.length === 11 && digits.startsWith('0')) return digits.slice(1);
  return digits;
};

const isValidPhone10 = (digits: string): boolean =>
  /^\d{10}$/.test(digits) && !/^(\d)\1{9}$/.test(digits);

const generateRequestId = (): string => {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
};

function CheckoutContent() {
  const { selectSession, items, total, clear, update, add } = useCart();
  const router = useRouter();
  const params = useParams();
  const token = (params?.token as string) || '';

  const [name, setName] = useState('');
  const [phone, setPhone] = useState('');
  const [phoneInput, setPhoneInput] = useState('');
  const [isEditingPhone, setIsEditingPhone] = useState(false);
  const [accountOpen, setAccountOpen] = useState(false);
  const [accountInitialTab, setAccountInitialTab] = useState<'active' | 'my-orders' | 'coupons'>('active');
  const [lookupMessage, setLookupMessage] = useState('');
  const [isLookingUp, setIsLookingUp] = useState(false);
  const [notes, setNotes] = useState('');
  const [loading, setLoading] = useState(false);
  const isSubmittingRef = useRef(false);
  const [error, setError] = useState('');
  const [tableInfo, setTableInfo] = useState<TableInfo | any>({});
  const [pastOrders, setPastOrders] = useState<CustomerPastOrder[]>([]);
  const [selectedOrderForBill, setSelectedOrderForBill] = useState<CustomerPastOrder | null>(null);
  const [showOfflineWaiterModal, setShowOfflineWaiterModal] = useState(false);

  // Loyalty & Coupon State
  const [loyaltyData, setLoyaltyData] = useState<{
    visit_count: number;
    target_visits: number;
    milestone_unlocked: boolean;
    eligible_coupon_code: string;
    reward_title: string;
    reward_description: string;
    discount_percent?: number;
    max_discount_paise?: number;
    loyalty_tier?: string;
  } | null>(null);
  const [loadingLoyalty, setLoadingLoyalty] = useState(false);
  const [couponCodeInput, setCouponCodeInput] = useState('');
  const [appliedCoupon, setAppliedCoupon] = useState<{
    code: string;
    title?: string;
    discountPaise: number;
    message?: string;
  } | null>(null);
  const [couponError, setCouponError] = useState('');
  const [availableCoupons, setAvailableCoupons] = useState<any[]>([]);

  const isOfflineOrUnavailable =
    tableInfo?.is_pos_online === false ||
    (tableInfo?.restaurant_status || '').toUpperCase() === 'OFFLINE';
  const isKitchenClosed = tableInfo?.ordering_enabled === false;
  const isTableSeated = (tableInfo?.status || '').toUpperCase() === 'OCCUPIED';
  useEffect(() => {
    if (tableInfo?.id) selectSession(token, tableInfo.current_seating_session_id);
  }, [selectSession, token, tableInfo?.id, tableInfo?.current_seating_session_id]);
  const prevTableStatusRef = useRef<string>('');

  useEffect(() => {
    prevTableStatusRef.current = (tableInfo?.status || '').toUpperCase();
  }, [tableInfo?.status]);

  useEffect(() => {
    try {
      const stored = sessionStorage.getItem('tableInfo');
      if (stored) {
        const parsed = JSON.parse(stored);
        if (parsed.token === token) setTableInfo(parsed);
      }
      const savedName = localStorage.getItem('customer_name');
      const savedPhone = localStorage.getItem('customer_phone');
      if (savedName) setName(savedName);
      if (savedPhone) {
        setPhone(savedPhone);
        setPhoneInput(savedPhone);
        loadPast(savedPhone, stored ? JSON.parse(stored).id : undefined);
      } else {
        setIsEditingPhone(true);
      }
    } catch {}

    if (token) {
      getTable(token)
        .then((res) => {
          if (res?.data) {
            setTableInfo((prev: any) => ({
              ...prev,
              ...res.data,
              token,
            }));
            try {
              sessionStorage.setItem('tableInfo', JSON.stringify({ ...res.data, token }));
            } catch {}
            const savedPhone = localStorage.getItem('customer_phone') || phone;
            loadPast(savedPhone, res.data.id);
          }
        })
        .catch(() => {});
    }
  }, [token]);

  // Fallback auto-poll table status every 5 seconds when unseated
  useEffect(() => {
    if (!token) return;
    const refresh = () => {
      getTable(token)
        .then((res) => {
          if (res?.data) {
            setTableInfo((prev: any) => {
              if (prev?.status !== res.data.status && res.data.status === 'OCCUPIED') {
                setError('');
                dynaura.success({
                  title: `Table ${res.data.table_number || ''} Seated!`,
                  description: 'Floor host has opened your table. Live ordering is active!',
                });
              }
              return { ...prev, ...res.data, token };
            });
            try {
              sessionStorage.setItem('tableInfo', JSON.stringify({ ...res.data, token }));
            } catch {}
          }
        })
        .catch(() => {});
    };
    const interval = setInterval(refresh, 5000);
    const stop = watchTable(tableInfo?.id, refresh);
    return () => { clearInterval(interval); stop(); };
  }, [tableInfo?.id, token]);

  const loadPast = async (ph?: string, tId?: string) => {
    const clean = (ph || '').replace(/\D/g, '');
    const activeTableId = tId || tableInfo?.id;
    if (clean.length < 10 && !activeTableId) {
      setPastOrders([]);
      return;
    }
    if (clean.length >= 10) {
      setLoadingLoyalty(true);
    }
    try {
      const [res, loyaltyRes, couponsRes] = await Promise.all([
        getCustomerOrders(clean, activeTableId),
        clean.length >= 10 ? getCustomerLoyalty(clean) : Promise.resolve(null),
        clean.length >= 10 ? getCoupons(clean) : Promise.resolve({ data: [] }),
      ]);

      if (res && Array.isArray(res.data)) {
        setPastOrders(res.data);
      } else {
        setPastOrders([]);
      }

      setLoyaltyData(loyaltyRes);
      if (loyaltyRes) {
        if (loyaltyRes.name && !name) {
          setName(loyaltyRes.name);
          try {
            localStorage.setItem('customer_name', loyaltyRes.name);
          } catch {}
        }
      }

      if (couponsRes && Array.isArray(couponsRes.data)) {
        setAvailableCoupons(couponsRes.data);
      }
    } catch {
      setPastOrders([]);
    } finally {
      setLoadingLoyalty(false);
    }
  };

  const lookupVersion = useRef(0);
  const handlePhoneInputChange = async (val: string) => {
    const clean = normalizePhone10(val).slice(0, 10);
    const version = ++lookupVersion.current;
    setName(clean === localStorage.getItem('customer_phone') ? localStorage.getItem('customer_name') || '' : '');
    setIsLookingUp(false);
    setPhoneInput(clean);
    setLookupMessage('');
    if (isValidPhone10(clean)) {
      setIsLookingUp(true);
      try {
        const info = await getCustomerLoyalty(clean);
        if (version !== lookupVersion.current) return;
        if (info?.name) {
          setName(info.name);
          setLookupMessage(`Found registered diner: ${info.name} 🎉`);
        } else {
          setLookupMessage('Enter your name, or verify your phone in Account to load your dining profile.');
        }
      } catch {
        setLookupMessage('');
      } finally {
        if (version === lookupVersion.current) setIsLookingUp(false);
      }
    }
  };

  const handleSavePhone = () => {
    const clean = normalizePhone10(phoneInput);
    const trimmedName = name.trim();
    if (isValidPhone10(clean)) {
      setPhone(clean);
      setPhoneInput(clean);
      setIsEditingPhone(false);
      try {
        localStorage.setItem('customer_phone', clean);
        localStorage.setItem('customer_name', trimmedName);
      } catch {}
      loadPast(clean, tableInfo?.id);
    }
  };

  // Sort past orders descending: recent ones on top
  const sortedPastOrders = useMemo(() => {
    return [...pastOrders].sort((a, b) => {
      const timeA = new Date(a.created_at || a.order?.created_at || 0).getTime();
      const timeB = new Date(b.created_at || b.order?.created_at || 0).getTime();
      return timeB - timeA;
    });
  }, [pastOrders]);

  // Separate active kitchen orders from delivered/completed orders
  const { activeOrders, completedOrders } = useMemo(() => {
    const active: CustomerPastOrder[] = [];
    const completed: CustomerPastOrder[] = [];

    for (const po of sortedPastOrders) {
      const st = (po.status || po.order?.status || '').toLowerCase();
      if (['placed', 'confirmed', 'accepted', 'in_preparation', 'preparing', 'cooking', 'ready', 'pending'].includes(st)) {
        active.push(po);
      } else {
        completed.push(po);
      }
    }
    return { activeOrders: active, completedOrders: completed };
  }, [sortedPastOrders]);

  // Tax rates dynamically loaded from database (configured by admin)
  const gstRate = typeof tableInfo?.gst_rate === 'number' ? tableInfo.gst_rate : 5.0;
  const cgstRate = typeof tableInfo?.cgst_rate === 'number' ? tableInfo.cgst_rate : gstRate / 2;
  const sgstRate = typeof tableInfo?.sgst_rate === 'number' ? tableInfo.sgst_rate : gstRate / 2;

  // Coupon & Bill Discount Logic
  const discountPaise = appliedCoupon ? appliedCoupon.discountPaise : 0;
  const discountedSubtotal = Math.max(0, total - discountPaise);
  const cgst = Math.round(discountedSubtotal * (cgstRate / 100));
  const sgst = Math.round(discountedSubtotal * (sgstRate / 100));
  const serviceCharge = Math.round(total * ((tableInfo?.service_charge_rate ?? 0) / 100));
  const estimatedTax = Math.round(discountedSubtotal * (gstRate / 100));
  const grandTotal = Math.round((discountedSubtotal + estimatedTax + serviceCharge) / 100) * 100;

  const applyCouponCode = (rawCode?: string) => {
    const code = (rawCode || couponCodeInput).trim().toUpperCase();
    setCouponError('');
    if (!code) {
      setCouponError('Please enter a coupon code.');
      return;
    }

    if (total <= 0) {
      setCouponError('Please add items to your cart before applying a coupon.');
      return;
    }

    // 1. Check if it is the 7th Visit Milestone Coupon (e.g. VISIT7FREE or matching loyaltyData)
    const isMilestoneCode =
      code === (loyaltyData?.eligible_coupon_code || 'VISIT7FREE').toUpperCase() ||
      code === 'VISIT7FREE' ||
      code === 'LUCKY7';

    if (isMilestoneCode) {
      const visits = loyaltyData?.visit_count || 0;
      const target = loyaltyData?.target_visits || 7;
      if (visits < target) {
        setCouponError(`This reward unlocks on your ${target}th dining visit! You currently have ${visits} of ${target} visits.`);
        return;
      }

      // Calculate 7-visit reward discount (e.g. 50% up to ₹500 cap)
      const pct = loyaltyData?.discount_percent || 50;
      const maxCapPaise = loyaltyData?.max_discount_paise || 50000;
      let calculatedDiscount = Math.round(total * (pct / 100));
      if (maxCapPaise > 0) {
        calculatedDiscount = Math.min(calculatedDiscount, maxCapPaise);
      }

      setAppliedCoupon({
        code,
        title: loyaltyData?.reward_title || '7th Visit Celebration Reward',
        discountPaise: calculatedDiscount,
        message: `${pct}% OFF applied (up to ${fmt(maxCapPaise)})`,
      });
      setCouponCodeInput(code);
      dynaura.success({
        title: '7th Visit Milestone Reward Applied!',
        description: `Saved ${fmt(calculatedDiscount)} on your celebratory dining visit.`,
      });
      return;
    }

    // 2. Check active coupons from public database
    const matched = availableCoupons.find((c) => (c.code || '').toUpperCase() === code);
    if (!matched) {
      // Check fallback codes like DESI100, FLAT50, etc.
      if (code === 'DESI100') {
        const minAmountPaise = 80000;
        if (total < minAmountPaise) {
          setCouponError('DESI100 requires a minimum order of ₹800.00.');
          return;
        }
        setAppliedCoupon({
          code: 'DESI100',
          title: 'Flat ₹100 OFF',
          discountPaise: 10000,
          message: '₹100 instant reduction applied',
        });
        dynaura.success({ title: 'Coupon DESI100 Applied!', description: 'Saved ₹100.00 on your order.' });
        return;
      }

      setCouponError('Invalid or expired coupon code.');
      return;
    }

    // Validate minimum spend
    const minOrderPaise = (matched.min_order_amount_paise ?? (matched.min_order_amount * 100)) || 0;
    if (total < minOrderPaise) {
      setCouponError(`This coupon requires a minimum order of ${fmt(minOrderPaise)}.`);
      return;
    }

    let calculatedDiscount = 0;
    const isFlat = (matched.discount_type || '').toUpperCase() === 'FLAT' || (matched.discount_type || '').toUpperCase() === 'FLAT_AMOUNT';
    if (isFlat) {
      calculatedDiscount = (matched.discount_value_paise ?? Math.round(matched.discount_value * 100)) || 0;
    } else {
      const pct = matched.discount_value || 10;
      calculatedDiscount = Math.round(total * (pct / 100));
      const maxDiscount = (matched.max_discount_amount_paise ?? Math.round((matched.max_discount_amount || 500) * 100)) || 0;
      if (maxDiscount > 0) {
        calculatedDiscount = Math.min(calculatedDiscount, maxDiscount);
      }
    }

    calculatedDiscount = Math.min(calculatedDiscount, total);

    setAppliedCoupon({
      code: matched.code,
      title: matched.title || matched.description || matched.code,
      discountPaise: calculatedDiscount,
      message: `${fmt(calculatedDiscount)} discount applied`,
    });
    setCouponCodeInput(matched.code);
    dynaura.success({
      title: `Coupon ${matched.code} Applied!`,
      description: `Saved ${fmt(calculatedDiscount)} on your order.`,
    });
  };

  const removeCoupon = () => {
    setAppliedCoupon(null);
    setCouponCodeInput('');
    setCouponError('');
  };

  const quickNotes = ['Less Spicy', 'Extra Chutney', 'Serve Warm', 'No Onion/Garlic'];

  const submitOrder = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isSubmittingRef.current || loading) return;
    setError('');

    const trimmedName = name.trim();
    if (!trimmedName) {
      setError('Please enter your name.');
      return;
    }

    const cleanPhone = normalizePhone10(isEditingPhone ? (phoneInput || phone) : (phone || phoneInput));
    if (!isValidPhone10(cleanPhone)) {
      setError('Please enter a valid 10-digit mobile number.');
      setIsEditingPhone(true);
      return;
    }
    if (isEditingPhone || phone !== cleanPhone) {
      setPhone(cleanPhone);
      setPhoneInput(cleanPhone);
      setIsEditingPhone(false);
    }

    if (items.length === 0) {
      setError('Your cart is empty. Add dishes from the menu.');
      return;
    }

    if (!isTableSeated) {
      setError(`Table ${tableInfo.table_number || ''} is unseated. Please ask floor staff to seat you before placing your order.`);
      dynaura.warning({
        title: `Table ${tableInfo.table_number || ''} Unseated`,
        description: 'Please ask floor captain to open your table before placing an order.',
      });
      return;
    }

    if (isOfflineOrUnavailable) {
      setShowOfflineWaiterModal(true);
      return;
    }

    if (isKitchenClosed) {
      setError('Kitchen is currently closed and not accepting digital orders.');
      dynaura.warning({
        title: 'Kitchen Closed',
        description: 'The kitchen is not accepting new digital orders right now. Please check with our staff.',
      });
      return;
    }

    isSubmittingRef.current = true;
    setLoading(true);

    try {
      // 1. Re-validate latest table seating & active session before dispatch
      let activeSessionId = tableInfo.current_seating_session_id;
      if (token) {
        try {
          const freshTable = await getTable(token);
          if (freshTable?.data) {
            setTableInfo((prev: any) => ({ ...prev, ...freshTable.data, token }));
            if (
              freshTable.data.is_pos_online === false ||
              (freshTable.data.restaurant_status || '').toUpperCase() === 'OFFLINE'
            ) {
              setShowOfflineWaiterModal(true);
              return;
            }
            if (freshTable.data.ordering_enabled === false) {
              setError('Kitchen is currently closed and not accepting digital orders.');
              dynaura.warning({
                title: 'Kitchen Closed',
                description: 'The kitchen is not accepting new digital orders right now.',
              });
              return;
            }
            if (freshTable.data.status !== 'OCCUPIED') {
              setError(`Table ${freshTable.data.table_number || ''} is unseated. Please ask floor staff to seat you before placing your order.`);
              dynaura.warning({
                title: `Table ${freshTable.data.table_number || ''} Unseated`,
                description: 'Please ask floor captain to open your table before placing an order.',
              });
              return;
            }
            if (!activeSessionId || freshTable.data.current_seating_session_id !== activeSessionId) {
              setError('This table has started a different sitting. Please review your basket.');
              return;
            }
          }
        } catch {
          setError("Unable to confirm this table. Retry when connected.");
          return;
        }
      }

      const orderItems = items.map((i) => ({
        menu_item_id: i.item.id,
        item_name: i.item.name,
        quantity: i.quantity,
        unit_price_paise: i.item.base_price_paise,
        notes: i.notes,
      }));

      const fingerprint = JSON.stringify([tableInfo.id, activeSessionId, cleanPhone, trimmedName, orderItems, notes, appliedCoupon?.code]);
      const previous = JSON.parse(sessionStorage.getItem('pending-checkout') || 'null');
      const requestId = previous?.fingerprint === fingerprint ? previous.id : generateRequestId();
      sessionStorage.setItem('pending-checkout', JSON.stringify({ fingerprint, id: requestId }));
      const res = await placeOrder({
        request_id: requestId,
        table_id: tableInfo.id,
        table_number: tableInfo.table_number,
        customer_name: trimmedName,
        customer_phone: cleanPhone,
        seating_session_id: activeSessionId,
        items: orderItems,
        notes: notes.trim() || undefined,
        coupon_code: appliedCoupon?.code,
        discount_paise: appliedCoupon?.discountPaise,
      });

      const orderData = res.data;

      // Store in sessionStorage for the bill/confirmation page
      sessionStorage.setItem(
        'lastOrder',
        JSON.stringify({
          request_id: requestId,
          order_id: orderData.id,
          order_number: orderData.order_number,
          table_number: tableInfo.table_number || 'Dining',
          section: tableInfo.section || 'Main Floor',
          customer_name: trimmedName,
          customer_phone: cleanPhone,
          items: orderData.items,
          subtotal_paise: orderData.subtotal_paise,
          discount_paise: orderData.discount_paise,
          applied_coupon_code: appliedCoupon?.code,
          cgst_paise: cgst,
          sgst_paise: sgst,
          cgst_rate: cgstRate,
          sgst_rate: sgstRate,
          grand_total_paise: orderData.total_amount_paise,
          created_at: new Date().toISOString(),
        })
      );

      try {
        localStorage.setItem('customer_name', trimmedName);
        localStorage.setItem('customer_phone', cleanPhone);
      } catch {}

      sessionStorage.removeItem('pending-checkout');
      clear();
      router.push(`/table/${token}/confirmation`);
    } catch (err: any) {
      const rawMsg = err?.message;
      const errMsg =
        typeof rawMsg === 'string'
          ? rawMsg
          : typeof rawMsg?.message === 'string'
          ? rawMsg.message
          : 'Failed to submit order. Please try again or alert staff.';

      if (err.isPosOffline || errMsg.includes('RESTAURANT_POS_OFFLINE')) {
        setShowOfflineWaiterModal(true);
        return;
      }
      setError(errMsg);
    } finally {
      isSubmittingRef.current = false;
      setLoading(false);
    }
  };

  return (
    <div className="max-w-md mx-auto min-h-dvh bg-[#f8f6f2] dark:bg-[#0c0e12] text-neutral-900 dark:text-neutral-100 pb-28 flex flex-col font-sans selection:bg-orange-100 dark:selection:bg-orange-950 transition-colors duration-200">
      {/* Header */}
      <header className="bg-white dark:bg-[#16181e] border-b border-neutral-200/70 dark:border-white/10 px-4 py-3 sticky top-0 z-30 flex items-center justify-between shadow-xs transition-colors duration-200">
        <div className="flex items-center gap-3">
          <button
            onClick={() => router.push(`/table/${token}`)}
            className="w-8 h-8 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-700 dark:text-neutral-300 flex items-center justify-center transition-colors cursor-pointer"
            aria-label="Back to menu"
          >
            <ArrowLeft size={16} weight="bold" />
          </button>
          <div>
            <h1 className="font-extrabold text-neutral-900 dark:text-neutral-100 text-sm leading-tight">Cart & Table Orders</h1>
            <p className="text-[11px] text-neutral-500 dark:text-neutral-400 mt-0.5">
              Table {tableInfo.table_number || 'Dining'} • {tableInfo.section || 'Dine-In Floor'}
            </p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <AccountButton onClick={() => setAccountOpen(true)} activeOrderCount={activeOrders.length} />
          <ThemeToggle />
        </div>
      </header>

      <form onSubmit={submitOrder} className="p-4 space-y-4 flex-1">
        {/* Offline / Kitchen Closed Restaurant Warning Banner */}
        {isOfflineOrUnavailable ? (
          <div className="p-3 bg-amber-50 dark:bg-amber-950/40 border border-amber-200/80 dark:border-amber-800/40 rounded-2xl text-xs flex items-start gap-2.5">
            <span className="w-2 h-2 rounded-full bg-amber-500 mt-1 shrink-0 animate-pulse" />
            <div className="flex-1 min-w-0">
              <div className="font-bold text-amber-900 dark:text-amber-200 text-[11px] uppercase tracking-wide">
                Ordering Unavailable (Restaurant Offline)
              </div>
              <p className="text-[11px] text-amber-800/90 dark:text-amber-300/80 leading-relaxed mt-0.5">
                Our restaurant system is currently offline and cannot receive digital orders. Please notify our staff to confirm your order.
              </p>
            </div>
            {tableInfo.restaurant_phone && (
              <a
                href={`tel:${tableInfo.restaurant_phone}`}
                className="px-2.5 py-1 rounded-lg bg-amber-200/80 dark:bg-amber-900/60 text-amber-950 dark:text-amber-100 font-bold text-[10px] shrink-0 hover:bg-amber-300 transition-colors"
              >
                Call
              </a>
            )}
          </div>
        ) : isKitchenClosed ? (
          <div className="p-3 bg-red-50 dark:bg-red-950/40 border border-red-200/80 dark:border-red-800/40 rounded-2xl text-xs flex items-start gap-2.5">
            <span className="w-2 h-2 rounded-full bg-red-500 mt-1 shrink-0" />
            <div className="flex-1 min-w-0">
              <div className="font-bold text-red-900 dark:text-red-200 text-[11px] uppercase tracking-wide">
                Kitchen Closed • Ordering Paused
              </div>
              <p className="text-[11px] text-red-800/90 dark:text-red-300/80 leading-relaxed mt-0.5">
                The kitchen is currently closed or not accepting new digital orders. Please check with our floor staff.
              </p>
            </div>
            {tableInfo.restaurant_phone && (
              <a
                href={`tel:${tableInfo.restaurant_phone}`}
                className="px-2.5 py-1 rounded-lg bg-red-200/80 dark:bg-red-900/60 text-red-950 dark:text-red-100 font-bold text-[10px] shrink-0 hover:bg-red-300 transition-colors"
              >
                Call
              </a>
            )}
          </div>
        ) : null}
        {/* Top: Customer Details Card */}
        {phone && !isEditingPhone ? (
          <div className="bg-white dark:bg-[#16181e] border border-neutral-200/80 dark:border-white/10 rounded-2xl p-3 flex items-center justify-between shadow-xs transition-colors duration-200">
            <div className="flex items-center gap-2.5 min-w-0">
              <div className="w-8 h-8 rounded-full bg-emerald-50 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400 flex items-center justify-center shrink-0">
                <User size={15} weight="bold" />
              </div>
              <div className="min-w-0">
                <div className="text-[10px] text-neutral-400 dark:text-neutral-500 font-bold uppercase tracking-wider flex items-center gap-1.5">
                  <span>Diner Details</span>
                  {loyaltyData?.loyalty_tier && (
                    <span className="text-[9px] px-1.5 py-0.2 rounded bg-amber-100 dark:bg-amber-950/70 text-amber-800 dark:text-amber-300 font-bold">
                      {loyaltyData.loyalty_tier}
                    </span>
                  )}
                </div>
                <div className="font-extrabold text-xs text-neutral-900 dark:text-neutral-100 truncate">
                  {name || 'Guest Diner'} • <span className="tabular-nums font-mono text-neutral-500 dark:text-neutral-400">+91 {phone}</span>
                </div>
              </div>
            </div>
            <button
              type="button"
              onClick={() => {
                setPhoneInput(phone);
                setIsEditingPhone(true);
              }}
              className="text-xs font-bold text-[#c21807] dark:text-orange-400 hover:underline cursor-pointer px-2 py-1 rounded-lg shrink-0"
            >
              Change
            </button>
          </div>
        ) : (
          <div className="bg-white dark:bg-[#16181e] border border-amber-200/90 dark:border-amber-900/40 rounded-2xl p-3.5 shadow-xs space-y-2.5 transition-colors duration-200">
            <div className="flex items-center justify-between">
              <span className="text-xs font-bold text-neutral-900 dark:text-neutral-100 flex items-center gap-1.5">
                <Phone size={15} weight="bold" className="text-[#c21807]" />
                <span>Enter Diner Details</span>
              </span>
              <span className="text-[10px] text-neutral-400 dark:text-neutral-500">Auto-loads your orders &amp; rewards</span>
            </div>

            <div className="space-y-2">
              <div className="flex gap-2">
                <span className="bg-neutral-100 dark:bg-white/10 border border-neutral-200 dark:border-white/10 rounded-xl px-2.5 py-2 text-xs font-bold text-neutral-600 dark:text-neutral-300 flex items-center gap-1">
                  +91
                </span>
                <input
                  type="tel"
                  maxLength={14}
                  value={phoneInput}
                  onChange={(e) => handlePhoneInputChange(e.target.value)}
                  placeholder="10-digit mobile number"
                  className="flex-1 bg-neutral-50 dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-neutral-900 dark:text-neutral-100 font-medium tabular-nums focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807]"
                />
              </div>

              {isLookingUp && (
                <div className="text-[10px] text-amber-600 dark:text-amber-400 flex items-center gap-1">
                  <span className="w-2.5 h-2.5 border-2 border-amber-600 border-t-transparent rounded-full animate-spin" />
                  <span>Looking up your dining profile...</span>
                </div>
              )}
              {lookupMessage && !isLookingUp && (
                <p className="text-[11px] font-bold text-emerald-600 dark:text-emerald-400">
                  {lookupMessage}
                </p>
              )}

              <div className="flex gap-2">
                <input
                  type="text"
                  value={name}
                  onChange={(e) => {
                    setName(e.target.value);
                  }}
                  placeholder="Your Full Name (e.g. Rahul Sharma)"
                  className="flex-1 bg-neutral-50 dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-neutral-900 dark:text-neutral-100 font-medium focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807]"
                />
                <button
                  type="button"
                  disabled={phoneInput.replace(/\D/g, '').length < 10 || !name.trim()}
                  onClick={handleSavePhone}
                  className="bg-[#c21807] hover:bg-[#a91c12] disabled:opacity-50 text-white text-xs font-bold px-4 py-2 rounded-xl transition-all cursor-pointer shadow-xs shrink-0"
                >
                  Save
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Customer Dining Loyalty & 7-Visit Milestone Tracker */}
        {phone && !isEditingPhone && !loyaltyData && (
          <button type="button" onClick={()=>setAccountOpen(true)}>{loadingLoyalty ? 'Loading visits…' : 'Open account to verify your phone and view visits'}</button>
        )}
        {phone && !isEditingPhone && loyaltyData && (
          <section className="bg-gradient-to-br from-amber-500/10 via-orange-500/5 to-amber-500/5 dark:from-amber-950/40 dark:via-orange-950/20 dark:to-neutral-900 border border-amber-300/80 dark:border-amber-600/40 rounded-3xl p-4 shadow-xs space-y-3 transition-colors duration-200">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <div className="w-7 h-7 rounded-lg bg-amber-500/20 text-amber-700 dark:text-amber-400 flex items-center justify-center shrink-0">
                  <Sparkle size={16} weight="fill" />
                </div>
                <div>
                  <h3 className="font-extrabold text-xs text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                    Loyalty Milestone &amp; Rewards
                  </h3>
                  <p className="text-[10px] text-neutral-500 dark:text-neutral-400">
                    Tier: <span className="font-bold text-amber-700 dark:text-amber-400">{loyaltyData?.loyalty_tier || 'BRONZE'}</span> • Verified Dining
                  </p>
                </div>
              </div>
              <span className="text-[11px] font-black text-amber-800 dark:text-amber-300 bg-amber-100/80 dark:bg-amber-900/60 px-2.5 py-0.5 rounded-full tabular-nums">
                {loyaltyData?.visit_count || 0} / {loyaltyData?.target_visits || 7} Visits
              </span>
            </div>

            {/* Progress Bar */}
            <div className="space-y-1">
              <div className="w-full bg-neutral-200 dark:bg-white/10 h-2 rounded-full overflow-hidden">
                <div
                  className="bg-gradient-to-r from-amber-500 to-orange-500 h-full rounded-full transition-all duration-500"
                  style={{
                    width: `${Math.min(100, Math.round(((loyaltyData?.visit_count || 0) / (loyaltyData?.target_visits || 7)) * 100))}%`,
                  }}
                />
              </div>
              <div className="flex justify-between items-center text-[10px] text-neutral-500 dark:text-neutral-400">
                <span>Start</span>
                <span>
                  {loyaltyData?.milestone_unlocked
                    ? 'Milestone Unlocked!'
                    : `${(loyaltyData?.target_visits || 7) - (loyaltyData?.visit_count || 0)} more visits to 7th Visit Reward`}
                </span>
                <span>7th Visit</span>
              </div>
            </div>

            {/* Unlocked Reward Banner */}
            {loyaltyData?.milestone_unlocked ? (
              <div className="bg-white/80 dark:bg-[#16181e]/90 border border-emerald-300 dark:border-emerald-700/60 rounded-2xl p-3 flex items-center justify-between gap-3 shadow-2xs">
                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="w-8 h-8 rounded-xl bg-emerald-50 dark:bg-emerald-950/60 text-emerald-600 dark:text-emerald-400 flex items-center justify-center shrink-0">
                    <Trophy size={18} weight="fill" />
                  </div>
                  <div className="min-w-0">
                    <div className="font-extrabold text-xs text-neutral-900 dark:text-neutral-100 truncate">
                      {loyaltyData.reward_title}
                    </div>
                    <div className="text-[10px] text-emerald-700 dark:text-emerald-400 font-medium">
                      Code: <strong className="font-mono">{loyaltyData.eligible_coupon_code}</strong> • 50% OFF up to ₹500
                    </div>
                  </div>
                </div>

                <button
                  type="button"
                  onClick={() => applyCouponCode(loyaltyData.eligible_coupon_code)}
                  disabled={appliedCoupon?.code === loyaltyData.eligible_coupon_code}
                  className="bg-emerald-600 hover:bg-emerald-700 disabled:opacity-60 text-white font-extrabold text-[11px] px-3 py-1.5 rounded-xl shadow-xs shrink-0 transition-all cursor-pointer active:scale-95"
                >
                  {appliedCoupon?.code === loyaltyData.eligible_coupon_code ? 'Applied' : 'Apply Reward'}
                </button>
              </div>
            ) : (
              <p className="text-[11px] text-neutral-600 dark:text-neutral-300 leading-relaxed bg-white/60 dark:bg-white/5 p-2.5 rounded-xl border border-amber-200/60 dark:border-white/5">
                Visit our restaurant <strong>7 times</strong> to unlock a massive celebration discount or free meal reward on your bill!
              </p>
            )}
          </section>
        )}

        {/* Table Banner Card (Pattern 3: Host-Seated State Machine) */}
        {isTableSeated ? (
          <div className="bg-emerald-50 dark:bg-emerald-950/40 border border-emerald-200/70 dark:border-emerald-800/40 rounded-2xl p-3 shadow-xs">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2.5">
                <div className="text-emerald-700 dark:text-emerald-400">
                  <Armchair size={22} weight="duotone" />
                </div>
                <div>
                  <div className="font-bold text-emerald-950 dark:text-emerald-200 text-xs">
                    Dine-in at Table {tableInfo.table_number || 'Dining'}
                  </div>
                  <div className="text-[10px] text-emerald-700 dark:text-emerald-400 mt-0.5">
                    Instant Kitchen Dispatch • Live Table Sync
                  </div>
                </div>
              </div>
              <span className="text-[10px] bg-emerald-600 text-white font-bold px-2 py-0.5 rounded-full">
                Active
              </span>
            </div>
            {pastOrders.some((p) => p.status !== 'cancelled' && p.payment_status !== 'paid') && (
              <div className="mt-2.5 pt-2 border-t border-emerald-200/60 dark:border-emerald-800/40 text-[11px] text-emerald-900 dark:text-emerald-200 flex items-center gap-1.5 font-medium">
                <ChefHat size={14} weight="bold" className="shrink-0 text-emerald-600 dark:text-emerald-400" />
                <span>Additional Dining Round: Items will be dispatched to the kitchen and consolidated into your single table bill.</span>
              </div>
            )}
          </div>
        ) : (
          <div className="bg-gradient-to-r from-amber-50 to-orange-50 dark:from-amber-950/50 dark:to-orange-950/30 border border-amber-300/80 dark:border-amber-700/60 rounded-2xl p-3 flex items-center justify-between shadow-xs">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-xl bg-amber-500/20 text-amber-700 dark:text-amber-400 flex items-center justify-center shrink-0">
                <Lock size={18} weight="bold" />
              </div>
              <div>
                <div className="font-extrabold text-amber-950 dark:text-amber-200 text-xs uppercase tracking-wide">
                  Table {tableInfo.table_number || 'Dining'} • Unseated
                </div>
                <div className="text-[10px] text-amber-800/90 dark:text-amber-300/80 mt-0.5">
                  Ask floor captain to seat table to activate order placement
                </div>
              </div>
            </div>
            <span className="text-[10px] bg-amber-600 text-white font-bold px-2 py-0.5 rounded-full uppercase tracking-wider">
              Locked
            </span>
          </div>
        )}

        {/* Current Round (In Cart) or Empty Cart State (Hidden if phone is registered) */}
        {items.length > 0 ? (
          <>
            <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 shadow-xs transition-colors duration-200">
              <div className="flex items-center justify-between pb-3 border-b border-neutral-100 dark:border-white/5">
                <h2 className="text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                  Current Round ({items.length})
                </h2>
                <button
                  type="button"
                  onClick={() => router.push(`/table/${token}`)}
                  className="text-xs font-bold text-[#c21807] dark:text-orange-400 hover:underline cursor-pointer"
                >
                  + Add More
                </button>
              </div>

              <div className="space-y-3 pt-3 divide-y divide-neutral-100 dark:divide-white/5">
                {items.map(({ item, quantity }) => (
                  <div key={item.id} className="pt-3 first:pt-0 flex items-center justify-between gap-3">
                    <div className="flex items-start gap-2 flex-1 min-w-0">
                      <span
                        className={`w-3.5 h-3.5 rounded-xs border-2 flex items-center justify-center shrink-0 mt-0.5 ${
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
                      <div className="min-w-0">
                        <div className="font-bold text-xs text-neutral-900 dark:text-neutral-100 truncate">{item.name}</div>
                        <div className="text-[11px] font-extrabold text-neutral-700 dark:text-neutral-400 tabular-nums mt-0.5">
                          {fmt(item.base_price_paise)}
                        </div>
                      </div>
                    </div>

                    {/* Inline Stepper Button */}
                    <div className="bg-emerald-600 dark:bg-emerald-600 text-white rounded-lg py-1 px-2 shadow-2xs flex items-center gap-2.5 shrink-0">
                      <button
                        type="button"
                        onClick={() => update(item.id, quantity - 1)}
                        className="font-black text-xs hover:opacity-80 active:scale-90 transition-transform cursor-pointer p-0.5"
                        aria-label="Decrease quantity"
                      >
                        <Minus size={11} weight="bold" />
                      </button>
                      <span className="text-xs font-extrabold tabular-nums select-none">{quantity}</span>
                      <button
                        type="button"
                        onClick={() => add(item)}
                        className="font-black text-xs hover:opacity-80 active:scale-90 transition-transform cursor-pointer p-0.5"
                        aria-label="Increase quantity"
                      >
                        <Plus size={11} weight="bold" />
                      </button>
                    </div>

                    <div className="w-16 text-right font-extrabold text-xs text-neutral-900 dark:text-neutral-100 tabular-nums shrink-0">
                      {fmt(item.base_price_paise * quantity)}
                    </div>
                  </div>
                ))}
              </div>
            </section>

            {/* Cooking Instructions Card */}
            <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 shadow-xs transition-colors duration-200">
              <label htmlFor="notes" className="block text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide mb-1.5 flex items-center gap-1.5">
                <ChefHat size={16} weight="bold" className="text-neutral-700 dark:text-neutral-300" />
                <span>Cooking Instructions / Note for Chef</span>
              </label>
              <input
                id="notes"
                type="text"
                className="w-full bg-neutral-50 dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-neutral-900 dark:text-neutral-100 placeholder:text-neutral-400 dark:placeholder:text-neutral-500 focus:bg-white dark:focus:bg-[#1f242d] focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807] transition-all"
                placeholder="e.g. Less spicy, extra onions, serve together..."
                value={notes}
                onChange={(e) => setNotes(e.target.value)}
              />
              {/* Quick chips */}
              <div className="flex gap-1.5 mt-2 overflow-x-auto no-scrollbar">
                {quickNotes.map((note) => (
                  <button
                    key={note}
                    type="button"
                    onClick={() => setNotes((prev) => (prev ? `${prev}, ${note}` : note))}
                    className="text-[10px] font-semibold bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-600 dark:text-neutral-300 px-2.5 py-1 rounded-full shrink-0 transition-colors cursor-pointer"
                  >
                    + {note}
                  </button>
                ))}
              </div>
            </section>

            {/* Guest Name Card */}
            <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 shadow-xs space-y-2 transition-colors duration-200">
              <div className="flex items-center gap-1.5 text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                <User size={15} weight="bold" />
                <span>Guest Name</span>
              </div>
              <input
                type="text"
                required
                className="w-full bg-neutral-50 dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-xl px-3 py-2 text-xs text-neutral-900 dark:text-neutral-100 placeholder:text-neutral-400 dark:placeholder:text-neutral-500 focus:bg-white dark:focus:bg-[#1f242d] focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807] transition-all font-medium"
                placeholder="e.g. Rahul Sharma"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </section>
          </>
        ) : !phone ? (
          <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-5 shadow-xs text-center space-y-2 transition-colors duration-200">
            <div className="w-12 h-12 bg-orange-100 dark:bg-white/10 text-orange-600 dark:text-orange-400 rounded-full flex items-center justify-center mx-auto mb-1">
              <ShoppingCart size={22} weight="duotone" />
            </div>
            <h2 className="text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
              Current Cart is Empty
            </h2>
            <p className="text-[11px] text-neutral-500 dark:text-neutral-400 max-w-xs mx-auto">
              No dishes in your current round yet. Browse our menu to add new items.
            </p>
            <button
              type="button"
              onClick={() => router.push(`/table/${token}`)}
              className="bg-[#c21807] hover:bg-[#a91c12] active:scale-95 text-white font-bold text-xs px-4 py-2.5 rounded-xl shadow-xs transition-all cursor-pointer inline-flex items-center gap-1.5"
            >
              <Plus size={14} weight="bold" />
              <span>Add Dishes from Menu</span>
            </button>
          </section>
        ) : null}

        {/* ACTIVE KITCHEN ORDERS (Separated from past delivered orders) */}
        {phone && activeOrders.length > 0 && (
          <div className="space-y-3 animate-fade-in-up stagger-1">
            <div className="flex items-center justify-between px-1">
              <div className="flex items-center gap-1.5 text-xs font-black font-display text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                <Clock size={16} weight="bold" className="text-amber-600 dark:text-amber-400 animate-pulse" />
                <span>Active Kitchen Orders ({activeOrders.length})</span>
              </div>
              <span className="text-[10px] font-bold bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300 border border-amber-200/80 dark:border-amber-800/60 px-2 py-0.5 rounded-full flex items-center gap-1">
                <span className="w-1.5 h-1.5 rounded-full bg-amber-500 animate-ping" />
                Live in Kitchen
              </span>
            </div>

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
                    onClick={() => setSelectedOrderForBill(po)}
                    className="bg-white dark:bg-[#16181e] rounded-2xl p-4 border border-amber-300/80 dark:border-amber-600/40 shadow-xs hover:border-amber-400 dark:hover:border-amber-500 active:scale-[0.99] transition-all cursor-pointer space-y-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span className="w-2 h-2 rounded-full bg-amber-500 animate-pulse shrink-0" />
                        <span className="font-extrabold text-xs text-amber-800 dark:text-amber-300 capitalize">
                          {orderStatus} in Kitchen
                        </span>
                        <span className="text-neutral-300 dark:text-neutral-700">•</span>
                        <span className="text-[11px] font-medium text-neutral-500 dark:text-neutral-400">
                          {orderDate.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
                        </span>
                      </div>
                      <span className="text-xs font-black text-neutral-900 dark:text-neutral-100 tabular-nums">
                        {fmt(orderTotal)}
                      </span>
                    </div>

                    <div className="space-y-1.5 text-xs">
                      {orderItems.map((pi) => (
                        <div key={pi.id} className="flex items-center justify-between text-neutral-600 dark:text-neutral-300">
                          <div className="flex items-center gap-2 min-w-0">
                            <span className="font-bold text-neutral-900 dark:text-neutral-100 tabular-nums text-[11px] shrink-0">
                              {pi.quantity} ×
                            </span>
                            <span className="truncate text-xs font-medium text-neutral-800 dark:text-neutral-200">
                              {pi.item_name}
                            </span>
                          </div>
                          <span className="text-[11px] font-medium tabular-nums text-neutral-500 dark:text-neutral-400 shrink-0 ml-2">
                            {fmt(pi.unit_price_paise * pi.quantity)}
                          </span>
                        </div>
                      ))}
                    </div>

                    <div className="pt-2.5 flex items-center justify-between text-xs border-t border-neutral-100 dark:border-white/5">
                      <span className="font-mono text-[10px] text-neutral-400 dark:text-neutral-500">
                        #{orderNum}
                      </span>
                      <div className="inline-flex items-center gap-1 text-[11px] font-bold text-amber-700 dark:text-amber-400 hover:underline">
                        <Receipt size={13} weight="bold" />
                        <span>View Bill</span>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {/* Completed Orders Link (Only Active Orders shown in Cart; Completed orders viewed in My Orders) */}
        {phone && completedOrders.length > 0 && (
          <div className="flex items-center justify-between p-3.5 bg-neutral-50 dark:bg-white/5 rounded-2xl border border-neutral-200/70 dark:border-white/5 text-xs">
            <div className="flex items-center gap-2 text-neutral-600 dark:text-neutral-400">
              <Receipt size={16} weight="bold" className="text-neutral-500" />
              <span>You have <strong>{completedOrders.length}</strong> completed {completedOrders.length === 1 ? 'order' : 'orders'}</span>
            </div>
            <button
              type="button"
              onClick={() => {
                setAccountInitialTab('my-orders');
                setAccountOpen(true);
              }}
              className="font-bold text-[#c21807] dark:text-orange-400 hover:underline inline-flex items-center gap-1 cursor-pointer"
            >
              <span>View in My Orders</span>
              <ArrowRight size={13} weight="bold" />
            </button>
          </div>
        )}

        {/* Coupon & Discount Offers Card */}
        {items.length > 0 && (
          <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 shadow-xs space-y-3 transition-colors duration-200">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide">
                <Tag size={15} weight="bold" className="text-[#c21807] dark:text-orange-400" />
                <span>Offers &amp; Coupons</span>
              </div>
              {appliedCoupon && (
                <span className="text-[10px] font-bold text-emerald-700 dark:text-emerald-400 bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 rounded-full border border-emerald-200/60 dark:border-emerald-800/60">
                  Coupon Active
                </span>
              )}
            </div>

            {appliedCoupon ? (
              <div className="bg-emerald-50 dark:bg-emerald-950/40 border border-emerald-300 dark:border-emerald-700/60 rounded-2xl p-3 flex items-center justify-between gap-3 shadow-2xs">
                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="w-8 h-8 rounded-xl bg-emerald-100 dark:bg-emerald-900/60 text-emerald-700 dark:text-emerald-300 flex items-center justify-center shrink-0">
                    <CheckCircle size={18} weight="fill" />
                  </div>
                  <div className="min-w-0">
                    <div className="font-mono font-extrabold text-xs text-emerald-950 dark:text-emerald-100 truncate">
                      {appliedCoupon.code}
                    </div>
                    <div className="text-[11px] text-emerald-700 dark:text-emerald-400 font-semibold">
                      Saved {fmt(appliedCoupon.discountPaise)} ({appliedCoupon.title})
                    </div>
                  </div>
                </div>

                <button
                  type="button"
                  onClick={removeCoupon}
                  className="w-7 h-7 rounded-full bg-emerald-200/60 dark:bg-emerald-800/60 text-emerald-800 dark:text-emerald-200 hover:bg-emerald-300 flex items-center justify-center transition-colors cursor-pointer shrink-0"
                  aria-label="Remove coupon"
                >
                  <X size={13} weight="bold" />
                </button>
              </div>
            ) : (
              <div className="space-y-2">
                <div className="flex gap-2">
                  <input
                    type="text"
                    value={couponCodeInput}
                    onChange={(e) => {
                      setCouponCodeInput(e.target.value.toUpperCase());
                      setCouponError('');
                    }}
                    placeholder="Enter coupon code (e.g. VISIT7FREE)"
                    className="flex-1 bg-neutral-50 dark:bg-white/5 border border-neutral-200 dark:border-white/10 rounded-xl px-3 py-2 text-xs font-mono font-bold text-neutral-900 dark:text-neutral-100 uppercase placeholder:normal-case placeholder:font-sans placeholder:font-normal placeholder:text-neutral-400 focus:outline-none focus:ring-2 focus:ring-[#c21807]/20 focus:border-[#c21807]"
                  />
                  <button
                    type="button"
                    onClick={() => applyCouponCode()}
                    disabled={!couponCodeInput.trim()}
                    className="bg-[#c21807] hover:bg-[#a91c12] disabled:opacity-50 text-white font-bold text-xs px-4 py-2 rounded-xl transition-all cursor-pointer shadow-xs active:scale-95 shrink-0"
                  >
                    Apply
                  </button>
                </div>

                {couponError && (
                  <p className="text-[11px] text-rose-600 dark:text-rose-400 font-medium flex items-center gap-1">
                    <WarningCircle size={13} weight="bold" className="shrink-0" />
                    <span>{couponError}</span>
                  </p>
                )}

                {/* Customer Account Held Coupon Suggestion Chips */}
                {(loyaltyData?.milestone_unlocked || availableCoupons.length > 0) && (
                  <div className="flex items-center gap-1.5 pt-1 overflow-x-auto no-scrollbar">
                    <span className="text-[10px] font-bold text-neutral-400 dark:text-neutral-500 uppercase tracking-wider shrink-0">
                      Your Coupons:
                    </span>
                    {loyaltyData?.milestone_unlocked && (
                      <button
                        type="button"
                        onClick={() => applyCouponCode(loyaltyData.eligible_coupon_code)}
                        className="text-[10px] font-bold bg-amber-100 dark:bg-amber-950/70 text-amber-800 dark:text-amber-300 border border-amber-300 dark:border-amber-700/60 px-2.5 py-1 rounded-full shrink-0 hover:bg-amber-200 transition-colors cursor-pointer flex items-center gap-1"
                      >
                        <Sparkle size={10} weight="fill" />
                        <span>{loyaltyData.eligible_coupon_code} (7th Visit Reward)</span>
                      </button>
                    )}
                    {availableCoupons.map((c) => (
                      <button
                        key={c.id || c.code}
                        type="button"
                        onClick={() => applyCouponCode(c.code)}
                        className="text-[10px] font-bold bg-emerald-50 dark:bg-emerald-950/60 hover:bg-emerald-100 dark:hover:bg-emerald-900/60 text-emerald-800 dark:text-emerald-300 px-2.5 py-1 rounded-full shrink-0 transition-colors cursor-pointer border border-emerald-300/70 dark:border-emerald-700/60"
                      >
                        {c.code}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
          </section>
        )}

        {/* Bill Summary - Only shown for dishes in current round */}
        {items.length > 0 && (
          <section className="bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 shadow-xs space-y-2 transition-colors duration-200">
            <h2 className="text-xs font-black text-neutral-900 dark:text-neutral-100 uppercase tracking-wide mb-2">Bill Summary</h2>

            <div className="flex justify-between text-xs text-neutral-600 dark:text-neutral-400">
              <span>Current Round Items</span>
              <span className="font-bold text-neutral-900 dark:text-neutral-100 tabular-nums">{fmt(total)}</span>
            </div>

            {appliedCoupon && appliedCoupon.discountPaise > 0 && (
              <div className="flex justify-between text-xs text-emerald-700 dark:text-emerald-400 font-semibold">
                <span className="flex items-center gap-1">
                  <Tag size={13} weight="bold" />
                  <span>Coupon ({appliedCoupon.code})</span>
                </span>
                <span className="font-bold tabular-nums">-{fmt(appliedCoupon.discountPaise)}</span>
              </div>
            )}

            <div className="flex justify-between text-xs text-neutral-500 dark:text-neutral-400">
              <span>CGST ({cgstRate}%)</span>
              <span className="font-semibold text-neutral-700 dark:text-neutral-300 tabular-nums">{fmt(cgst)}</span>
            </div>

            <div className="flex justify-between text-xs text-neutral-500 dark:text-neutral-400">
              <span>SGST ({sgstRate}%)</span>
              <span className="font-semibold text-neutral-700 dark:text-neutral-300 tabular-nums">{fmt(sgst)}</span>
            </div>

            <div className="border-t border-neutral-100 dark:border-white/10 pt-2 flex justify-between items-baseline font-bold text-xs text-neutral-800 dark:text-neutral-200">
              <span>This Round Total</span>
              <span className="text-sm font-extrabold text-[#c21807] dark:text-orange-400 tabular-nums">{fmt(grandTotal)}</span>
            </div>
          </section>
        )}

        {/* Error Notice */}
        {error && (
          <div className="p-3 bg-rose-50 dark:bg-rose-950/60 border border-rose-200 dark:border-rose-900/60 rounded-xl text-rose-700 dark:text-rose-300 text-xs font-semibold flex items-center gap-2">
            <WarningCircle size={16} weight="bold" className="shrink-0" />
            <span>{error}</span>
          </div>
        )}

        {/* Fixed Sticky Order Bar */}
        <div className="fixed bottom-0 inset-x-0 bg-white dark:bg-[#16181e] border-t border-neutral-200 dark:border-white/10 p-4 z-40 shadow-xl transition-colors duration-200">
          <div className="max-w-md mx-auto flex items-center justify-between gap-4">
            {items.length > 0 ? (
              <>
                <div>
                  <div className="text-[10px] text-neutral-400 dark:text-neutral-500 font-bold uppercase tracking-wider">
                    To Pay
                  </div>
                  <div className="text-lg font-black text-neutral-900 dark:text-neutral-100 leading-tight tabular-nums">
                    {fmt(grandTotal)}
                  </div>
                </div>

                {isOfflineOrUnavailable ? (
                  <button
                    type="button"
                    disabled
                    className="flex-1 bg-amber-100 dark:bg-amber-950/60 text-amber-900 dark:text-amber-200 font-extrabold text-xs py-3.5 px-4 rounded-2xl border border-amber-300/80 dark:border-amber-800/50 flex items-center justify-center gap-1.5 cursor-not-allowed opacity-90"
                  >
                    <Lock size={16} weight="bold" />
                    <span>Restaurant Offline • Ordering Disabled</span>
                  </button>
                ) : isKitchenClosed ? (
                  <button
                    type="button"
                    disabled
                    className="flex-1 bg-red-100 dark:bg-red-950/60 text-red-900 dark:text-red-200 font-extrabold text-xs py-3.5 px-4 rounded-2xl border border-red-300/80 dark:border-red-800/50 flex items-center justify-center gap-1.5 cursor-not-allowed opacity-90"
                  >
                    <Lock size={16} weight="bold" />
                    <span>Kitchen Closed • Ordering Paused</span>
                  </button>
                ) : !isTableSeated ? (
                  <button
                    type="button"
                    onClick={() => {
                      dynaura.warning({
                        title: `Table ${tableInfo.table_number || ''} is Unseated`,
                        description: 'Please ask restaurant staff to seat this table before ordering.',
                      });
                    }}
                    className="flex-1 bg-neutral-200 dark:bg-white/10 hover:bg-neutral-300 dark:hover:bg-white/15 text-neutral-600 dark:text-neutral-300 font-extrabold text-xs py-3.5 px-4 rounded-2xl shadow-xs flex items-center justify-center gap-2 transition-all cursor-pointer active:scale-95 border border-neutral-300/80 dark:border-white/10"
                  >
                    <Lock size={16} weight="bold" />
                    <span>Table Unseated • Ask Host</span>
                  </button>
                ) : (
                  <button
                    type="submit"
                    disabled={loading}
                    className="flex-1 bg-emerald-600 hover:bg-emerald-700 active:scale-[0.98] disabled:opacity-60 text-white font-extrabold text-xs py-3.5 px-5 rounded-2xl shadow-lg shadow-emerald-950/30 flex items-center justify-center gap-2 transition-all cursor-pointer"
                  >
                    {loading ? (
                      <>
                        <span className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
                        <span>Sending to Kitchen...</span>
                      </>
                    ) : (
                      <>
                        <span>Send Order to Kitchen</span>
                        <PaperPlaneTilt size={16} weight="bold" />
                      </>
                    )}
                  </button>
                )}
              </>
            ) : (
              <button
                type="button"
                onClick={() => router.push(`/table/${token}`)}
                className="w-full bg-[#c21807] hover:bg-[#a91c12] active:scale-[0.98] text-white font-extrabold text-xs py-3.5 px-5 rounded-2xl shadow-lg shadow-red-950/30 flex items-center justify-center gap-2 transition-all cursor-pointer"
              >
                <Plus size={16} weight="bold" />
                <span>Add Dishes from Menu</span>
              </button>
            )}
          </div>
        </div>
      </form>

      {/* Digital Bill Receipt Modal (Shown when clicking any order) */}
      {selectedOrderForBill && (
        <div
          className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-end sm:items-center justify-center p-0 sm:p-4 animate-fade-in"
          onClick={() => setSelectedOrderForBill(null)}
        >
          <div
            className="w-full max-w-md bg-white dark:bg-[#16181e] rounded-t-3xl sm:rounded-3xl border border-neutral-200/80 dark:border-white/10 p-5 shadow-2xl max-h-[85vh] overflow-y-auto no-scrollbar space-y-4 text-neutral-900 dark:text-neutral-100 double-bezel animate-slide-up-spring sm:animate-scale-spring"
            onClick={(e) => e.stopPropagation()}
          >
            {/* Modal Header */}
            <div className="flex items-center justify-between pb-3 border-b border-neutral-100 dark:border-white/10">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-full bg-orange-100 dark:bg-white/10 text-orange-600 dark:text-orange-400 flex items-center justify-center">
                  <Receipt size={16} weight="bold" />
                </div>
                <div>
                  <h3 className="font-black font-display text-sm text-neutral-900 dark:text-neutral-100">
                    Order Receipt #{selectedOrderForBill.order_number || selectedOrderForBill.order?.order_number || 'ORD'}
                  </h3>
                  <p className="text-[11px] text-neutral-500 dark:text-neutral-400">
                    Table {tableInfo.table_number || 'Dining'} • {tableInfo.section || 'Main Floor'}
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => setSelectedOrderForBill(null)}
                className="w-7 h-7 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-600 dark:text-neutral-300 flex items-center justify-center cursor-pointer transition-colors"
                aria-label="Close bill"
              >
                <X size={15} weight="bold" />
              </button>
            </div>

            {/* Order Status & Time */}
            <div className="bg-neutral-50 dark:bg-white/5 rounded-2xl p-3 border border-neutral-100 dark:border-white/5 flex items-center justify-between text-xs">
              <div>
                <span className="text-[10px] text-neutral-400 uppercase font-bold tracking-wider block">Ordered At</span>
                <span className="font-bold text-neutral-800 dark:text-neutral-200 text-xs">
                  {new Date(selectedOrderForBill.created_at || selectedOrderForBill.order?.created_at || Date.now()).toLocaleString('en-IN', {
                    dateStyle: 'medium',
                    timeStyle: 'short',
                  })}
                </span>
              </div>
              <div className="text-right">
                <span className="text-[10px] text-neutral-400 uppercase font-bold tracking-wider block">Status</span>
                <span className="text-[10px] font-black uppercase px-2 py-0.5 rounded-full bg-emerald-100 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400">
                  {selectedOrderForBill.status || selectedOrderForBill.order?.status || 'Confirmed'}
                </span>
              </div>
            </div>

            {/* Line Items */}
            <div className="space-y-2">
              <div className="text-[10px] font-black uppercase text-neutral-400 tracking-wider">Dishes Ordered</div>
              <div className="space-y-2 divide-y divide-neutral-100 dark:divide-white/5">
                {(selectedOrderForBill.items || []).map((item) => (
                  <div key={item.id} className="pt-2 first:pt-0 flex items-start justify-between gap-2 text-xs">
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

            {/* Bill Breakdown with dynamic GST */}
            {(() => {
              const subtotal = selectedOrderForBill.subtotal_paise ?? selectedOrderForBill.order?.subtotal_paise ?? 0;
              const totalAmt = selectedOrderForBill.total_amount_paise ?? selectedOrderForBill.order?.total_amount_paise ?? 0;
              const taxAmt = selectedOrderForBill.tax_paise ?? selectedOrderForBill.order?.tax_paise ?? Math.max(0, totalAmt - subtotal);

              const billCgstRate = typeof selectedOrderForBill.cgst_rate === 'number'
                ? selectedOrderForBill.cgst_rate
                : (typeof selectedOrderForBill.order?.cgst_rate === 'number'
                    ? selectedOrderForBill.order.cgst_rate
                    : (subtotal > 0 && taxAmt > 0
                        ? Math.round(((taxAmt / subtotal) * 50.0) * 10) / 10
                        : cgstRate));

              const billSgstRate = typeof selectedOrderForBill.sgst_rate === 'number'
                ? selectedOrderForBill.sgst_rate
                : (typeof selectedOrderForBill.order?.sgst_rate === 'number'
                    ? selectedOrderForBill.order.sgst_rate
                    : (subtotal > 0 && taxAmt > 0
                        ? Math.round(((taxAmt / subtotal) * 50.0) * 10) / 10
                        : sgstRate));

              const totalRate = billCgstRate + billSgstRate;
              const cgstAmtPaise = totalRate > 0 ? Math.round(taxAmt * (billCgstRate / totalRate)) : Math.round(taxAmt / 2);
              const sgstAmtPaise = taxAmt - cgstAmtPaise;

              return (
                <div className="pt-3 border-t border-neutral-200/70 dark:border-white/10 space-y-1.5 text-xs">
                  <div className="flex justify-between text-neutral-600 dark:text-neutral-400">
                    <span>Items Subtotal</span>
                    <span className="font-bold text-neutral-900 dark:text-neutral-100 tabular-nums">{fmt(subtotal)}</span>
                  </div>
                  <div className="flex justify-between text-neutral-500 dark:text-neutral-400">
                    <span>CGST ({billCgstRate}%)</span>
                    <span className="font-semibold text-neutral-700 dark:text-neutral-300 tabular-nums">{fmt(cgstAmtPaise)}</span>
                  </div>
                  <div className="flex justify-between text-neutral-500 dark:text-neutral-400">
                    <span>SGST ({billSgstRate}%)</span>
                    <span className="font-semibold text-neutral-700 dark:text-neutral-300 tabular-nums">{fmt(sgstAmtPaise)}</span>
                  </div>
                  <div className="border-t border-dashed border-neutral-200 dark:border-white/10 pt-2 flex justify-between items-baseline font-black text-sm text-neutral-900 dark:text-neutral-100">
                    <span>Round Total Bill</span>
                    <span className="text-base text-[#c21807] dark:text-orange-400 tabular-nums">{fmt(totalAmt)}</span>
                  </div>
                </div>
              );
            })()}

            {/* Bill Footer info */}
            <div className="p-2.5 rounded-xl bg-neutral-100/70 dark:bg-white/5 text-[10px] text-neutral-500 dark:text-neutral-400 text-center font-medium">
              Tax rates & billing synchronized live from GuruKripa Dhaba POS system.
            </div>

            <button
              type="button"
              onClick={() => setSelectedOrderForBill(null)}
              className="w-full bg-neutral-900 dark:bg-white hover:bg-neutral-800 dark:hover:bg-neutral-200 text-white dark:text-neutral-900 font-bold text-xs py-3 rounded-xl transition-all cursor-pointer"
            >
              Done / Close Receipt
            </button>
          </div>
        </div>
      )}

      {/* Offline Restaurant POS Modal: Call Staff For Order Confirmation */}
      {showOfflineWaiterModal && (
        <div
          className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-end sm:items-center justify-center p-0 sm:p-4 animate-fade-in"
          onClick={() => setShowOfflineWaiterModal(false)}
        >
          <div
            className="w-full max-w-md bg-white dark:bg-[#16181e] rounded-t-3xl sm:rounded-3xl border border-neutral-200/80 dark:border-white/10 p-5 shadow-2xl max-h-[90vh] overflow-y-auto no-scrollbar space-y-4 text-neutral-900 dark:text-neutral-100 animate-slide-up-spring sm:animate-scale-spring"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between pb-3 border-b border-neutral-100 dark:border-white/10">
              <div className="flex items-center gap-2.5">
                <div className="w-10 h-10 rounded-2xl bg-amber-100 dark:bg-amber-950/60 text-amber-700 dark:text-amber-400 flex items-center justify-center border border-amber-200/70 dark:border-amber-800/40 shrink-0">
                  <WarningCircle size={22} weight="bold" />
                </div>
                <div>
                  <h3 className="font-black text-sm text-neutral-900 dark:text-neutral-100">
                    Restaurant System Offline
                  </h3>
                  <p className="text-[11px] text-amber-700 dark:text-amber-400 font-bold">
                    Please call staff for order confirmation
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => setShowOfflineWaiterModal(false)}
                className="w-7 h-7 rounded-full bg-neutral-100 dark:bg-white/10 hover:bg-neutral-200 dark:hover:bg-white/15 text-neutral-600 dark:text-neutral-300 flex items-center justify-center cursor-pointer transition-colors"
                aria-label="Close modal"
              >
                <X size={15} weight="bold" />
              </button>
            </div>

            {/* Table Info Badge */}
            <div className="bg-amber-50 dark:bg-amber-950/30 rounded-2xl p-3 border border-amber-200/80 dark:border-amber-800/40 flex items-center justify-between text-xs">
              <div>
                <span className="text-[10px] text-amber-700 dark:text-amber-400 font-extrabold uppercase tracking-wider block">
                  Your Table Location
                </span>
                <span className="font-extrabold text-neutral-900 dark:text-neutral-100 text-sm">
                  Table {tableInfo.table_number || 'Dining'} • {tableInfo.section || 'Main Floor'}
                </span>
              </div>
              <div className="text-right">
                <span className="text-[10px] text-neutral-400 uppercase font-bold tracking-wider block">
                  Guest
                </span>
                <span className="font-bold text-neutral-800 dark:text-neutral-200 text-xs">
                  {name.trim() || 'Guest'}
                </span>
              </div>
            </div>

            {/* Items Selected */}
            <div className="space-y-2">
              <div className="text-[10px] font-black uppercase text-neutral-400 dark:text-neutral-500 tracking-wider">
                Dishes to Confirm with Waiter ({items.reduce((acc, i) => acc + i.quantity, 0)})
              </div>
              <div className="bg-neutral-50 dark:bg-white/5 rounded-2xl p-3 border border-neutral-100 dark:border-white/5 space-y-2">
                {items.map((i) => (
                  <div key={i.item.id} className="flex justify-between items-start text-xs">
                    <div className="flex-1 pr-2">
                      <div className="font-bold text-neutral-900 dark:text-neutral-100">
                        {i.quantity} × {i.item.name}
                      </div>
                      {i.notes && <div className="text-[10px] text-neutral-400 italic">({i.notes})</div>}
                    </div>
                    <span className="font-bold text-neutral-900 dark:text-neutral-100 tabular-nums">
                      {fmt(i.item.base_price_paise * i.quantity)}
                    </span>
                  </div>
                ))}
                <div className="pt-2 border-t border-neutral-200/60 dark:border-white/10 flex justify-between items-baseline font-black text-xs">
                  <span>Estimated Total</span>
                  <span className="text-sm text-[#c21807] dark:text-orange-400 tabular-nums">{fmt(grandTotal)}</span>
                </div>
              </div>
            </div>

            {/* Instructions Callout */}
            <div className="p-3 rounded-2xl bg-neutral-100/80 dark:bg-white/5 text-[11px] text-neutral-600 dark:text-neutral-400 space-y-1">
              <div className="font-bold text-neutral-800 dark:text-neutral-200">What to do next:</div>
              <p className="leading-relaxed">
                Our kitchen dispatch computer is currently offline, so online submissions cannot be received automatically. Please call your server or show them this screen so they can confirm and prepare your dishes immediately.
              </p>
            </div>

            {/* Action Buttons */}
            <div className="space-y-2 pt-1">
              {tableInfo.restaurant_phone && (
                <a
                  href={`tel:${tableInfo.restaurant_phone}`}
                  className="w-full bg-emerald-600 hover:bg-emerald-700 text-white font-bold text-xs py-3 rounded-xl flex items-center justify-center gap-1.5 transition-all shadow-xs"
                >
                  <Phone size={14} weight="bold" />
                  <span>Call Staff Directly ({tableInfo.restaurant_phone})</span>
                </a>
              )}
              <button
                type="button"
                onClick={() => setShowOfflineWaiterModal(false)}
                className="w-full bg-neutral-900 dark:bg-white hover:bg-neutral-800 dark:hover:bg-neutral-200 text-white dark:text-neutral-900 font-bold text-xs py-3 rounded-xl transition-all cursor-pointer"
              >
                I Have Informed the Staff / Close
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Swiggy/Zomato style Customer Account Drawer */}
      <CustomerAccountDrawer
        isOpen={accountOpen}
        onClose={() => {
          setAccountOpen(false);
          const saved = localStorage.getItem('customer_phone') || '';
          if (saved) {
            setPhone(saved); setPhoneInput(saved); setName(localStorage.getItem('customer_name') || '');
            void loadPast(saved, tableInfo?.id);
          }
        }}
        tableToken={token}
        tableId={tableInfo?.id}
        tableNumber={tableInfo?.table_number}
        onApplyCoupon={(code) => applyCouponCode(code)}
        initialTab={accountInitialTab}
      />
    </div>
  );
}

export default function CheckoutPage() {
  return (
    <Suspense
      fallback={
        <div className="max-w-md mx-auto min-h-dvh flex items-center justify-center text-xs text-neutral-400">
          Loading checkout...
        </div>
      }
    >
      <CheckoutContent />
    </Suspense>
  );
}
