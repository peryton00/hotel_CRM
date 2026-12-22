"use client";

import { watchTable } from "@/lib/table-notifications";
import { useState, useMemo, useEffect, useRef } from "react";
import { useRouter } from "next/navigation";
import { useCart } from "@/lib/cart-context";
import { getTable, subscribeRestaurantStatus } from "@/lib/api";
import { dynaura } from "dynaura";
import type { MenuCategory, MenuItem, TableInfo } from "@/lib/types";
import { CustomerAccountDrawer, AccountButton } from "@/components/CustomerAccountDrawer";
import {
  MagnifyingGlass,
  X,
  BowlFood,
  ListDashes,
  Plus,
  Minus,
  ArrowRight,
  Sun,
  Moon,
  ShoppingCart,
} from "@phosphor-icons/react";

const fmt = (paise: number) => `₹${(paise / 100).toFixed(0)}`;

export default function MenuClient({
  table,
  categories,
  items,
  token,
}: {
  table: TableInfo;
  categories: MenuCategory[];
  items: MenuItem[];
  token: string;
}) {
  const { selectSession, add, update, items: cartItems, count, total } = useCart();
  const [menuItems] = useState<MenuItem[]>(items);
  const [search, setSearch] = useState("");
  const [filterType, setFilterType] = useState<"all" | "veg" | "non-veg">(
    "all",
  );
  const [isMenuDrawerOpen, setIsMenuDrawerOpen] = useState(false);
  const [accountOpen, setAccountOpen] = useState(false);
  const [isDark, setIsDark] = useState(false);
  const [tableStatus, setTableStatus] = useState<string>(
    (table.status || "AVAILABLE").toUpperCase(),
  );
  const [isPosOnline, setIsPosOnline] = useState<boolean>(table.is_pos_online ?? true);
  const [restaurantStatus, setRestaurantStatus] = useState<string>(
    (table.restaurant_status || "ONLINE").toUpperCase(),
  );
  const [seatingSessionId, setSeatingSessionId] = useState<string | undefined>(
    table.current_seating_session_id,
  );
  useEffect(() => { selectSession(token, seatingSessionId); }, [selectSession, token, seatingSessionId]);
  const prevStatusRef = useRef((table.status || "AVAILABLE").toUpperCase());

  useEffect(() => {
    prevStatusRef.current = (tableStatus || '').toUpperCase();
  }, [tableStatus]);

  useEffect(() => {
    return subscribeRestaurantStatus((status) => {
      setIsPosOnline(status.is_pos_online);
      setRestaurantStatus(status.restaurant_status);
    });
  }, []);

  const router = useRouter();
  const searchInputRef = useRef<HTMLInputElement>(null);

  const [orderingEnabled, setOrderingEnabled] = useState(table.ordering_enabled);
  const isOfflineOrUnavailable = !isPosOnline || restaurantStatus === "OFFLINE";
  const isKitchenClosed = orderingEnabled === false;
  const isUnseated =
    (tableStatus || '').toUpperCase() !== "OCCUPIED" || !seatingSessionId;
  const isTableSeated = !isOfflineOrUnavailable && !isKitchenClosed && !isUnseated;

  const getOrderingDisabledReason = () => {
    if (isOfflineOrUnavailable) {
      return {
        title: "Restaurant Offline",
        description: "Our digital ordering system is currently unavailable. Please call staff to place your order directly.",
      };
    }
    if (isKitchenClosed) {
      return {
        title: "Kitchen Closed",
        description: "The kitchen is not accepting new digital orders right now. Please check with your server.",
      };
    }
    return {
      title: `Table ${table.table_number || token} Unseated`,
      description: "Please ask our floor captain to open your dining table before adding dishes.",
    };
  };

  const statusCheckInFlightRef = useRef(false);

  const checkStatusNow = async (silent = false) => {
    if (statusCheckInFlightRef.current) return;
    statusCheckInFlightRef.current = true;
    try {
      const res = await getTable(token);
      if (res?.data?.is_pos_online !== undefined) {
        setIsPosOnline(Boolean(res.data.is_pos_online));
      }
      if (res?.data?.restaurant_status) {
        setRestaurantStatus(String(res.data.restaurant_status).toUpperCase());
      }
      if (res?.data) setOrderingEnabled(res.data.ordering_enabled);
      const newStatus = res?.data?.status ? res.data.status.toUpperCase() : undefined;
      if (res?.data?.current_seating_session_id) {
        setSeatingSessionId(res.data.current_seating_session_id);
      } else if (newStatus && newStatus !== "OCCUPIED") {
        setSeatingSessionId(undefined);
      }
      if (newStatus) {
        setTableStatus(newStatus);
        if (newStatus === "OCCUPIED" && (!silent || prevStatusRef.current !== newStatus)) {
          dynaura.success({
            title: `Table ${table.table_number || token} Seated!`,
            description: "Ordering unlocked! Welcome to GuruKripa Dhaba.",
          });
        } else if (!silent) {
          dynaura.info({
            title: `Table ${table.table_number || token} Unseated`,
            description:
              "Please ask our floor host or waiter to open your table.",
          });
        }
      }
    } catch {
      setIsPosOnline(false);
      if (!silent) {
        dynaura.error({
          title: "Connection Error",
          description: "Could not reach server to check table status.",
        });
      }
    } finally {
      statusCheckInFlightRef.current = false;
    }
  };

  // Auto-poll table & POS online status (fallback alongside realtime watchTable)
  useEffect(() => {
    const interval = setInterval(() => {
      if (typeof document !== "undefined" && document.hidden) return;
      void checkStatusNow(true);
    }, tableStatus === "OCCUPIED" ? 30000 : 15000);
    const stop = watchTable(table.id, () => void checkStatusNow(true));
    return () => { clearInterval(interval); stop(); };
  }, [tableStatus, token, table.id]);

  // Initialize theme from document/localStorage
  useEffect(() => {
    try {
      const isHtmlDark = document.documentElement.classList.contains("dark");
      setIsDark(isHtmlDark);
    } catch {}
  }, []);

  const toggleTheme = () => {
    const nextDark = !isDark;
    setIsDark(nextDark);
    const themeStr = nextDark ? "dark" : "light";
    if (nextDark) {
      document.documentElement.classList.add("dark");
      document.documentElement.setAttribute("data-theme", "dark");
    } else {
      document.documentElement.classList.remove("dark");
      document.documentElement.setAttribute("data-theme", "light");
    }
    try {
      localStorage.setItem("customer_theme", themeStr);
    } catch {}
  };

  // Persist table context in sessionStorage
  useEffect(() => {
    try {
      sessionStorage.setItem(
        "tableInfo",
        JSON.stringify({
          id: table.id,
          table_number: table.table_number,
          section: table.section,
          status: tableStatus,
          ordering_enabled: orderingEnabled,
          current_seating_session_id: seatingSessionId,
          token,
          gst_rate: table.gst_rate ?? 5.0,
          cgst_rate: table.cgst_rate ?? (table.gst_rate ?? 5.0) / 2,
          sgst_rate: table.sgst_rate ?? (table.gst_rate ?? 5.0) / 2,
          service_charge_rate: table.service_charge_rate ?? 0.0,
          restaurant_phone: table.restaurant_phone,
          is_pos_online: isPosOnline,
          restaurant_status: restaurantStatus,
        }),
      );
    } catch {}
  }, [table, token, tableStatus, seatingSessionId, orderingEnabled, isPosOnline]);

  const activeCategories = useMemo(
    () =>
      categories
        .filter((c) => c.is_active)
        .sort((a, b) => a.display_order - b.display_order),
    [categories],
  );

  const filtered = useMemo(() => {
    let list = menuItems.filter((i) => i.is_available);
    if (filterType === "veg") list = list.filter((i) => i.is_veg);
    if (filterType === "non-veg") list = list.filter((i) => !i.is_veg);
    if (search.trim()) {
      const q = search.toLowerCase();
      list = list.filter(
        (i) =>
          i.name.toLowerCase().includes(q) ||
          i.description?.toLowerCase().includes(q),
      );
    }
    return list;
  }, [menuItems, search, filterType]);

  const getQty = (id: string) =>
    cartItems.find((i) => i.item.id === id)?.quantity ?? 0;

  // Group items by category so jumping scrolls directly to that section
  const groupedSections = useMemo(() => {
    return activeCategories
      .map((cat) => ({
        category: cat,
        items: filtered.filter((i) => i.category_id === cat.id),
      }))
      .filter((section) => section.items.length > 0);
  }, [filtered, activeCategories]);

  const scrollToCategory = (catId: string | null) => {
    setIsMenuDrawerOpen(false);
    if (!catId) {
      window.scrollTo({ top: 0, behavior: "smooth" });
      return;
    }
    requestAnimationFrame(() => {
      document
        .getElementById(`menu-cat-${catId}`)
        ?.scrollIntoView({ behavior: "smooth", block: "start" });
    });
  };

  return (
    <div className="w-full min-h-dvh pb-[calc(7.5rem+env(safe-area-inset-bottom))] bg-[#f8f6f2] dark:bg-[#0c0e12] text-neutral-900 dark:text-neutral-100 flex flex-col font-sans selection:bg-orange-100 dark:selection:bg-orange-950 transition-colors duration-200">
      {/* 1. Sticky Brand, Search & Category Header */}
      <div className="sticky top-0 z-30">
        <header className="bg-white dark:bg-[#16181e] border-b border-neutral-200/70 dark:border-white/10 pt-[max(0.875rem,env(safe-area-inset-top))] pb-3 shadow-xs transition-colors duration-200">
          <div className="max-w-6xl mx-auto px-4">
            <div className="flex items-center justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0 flex-1">
                <div className="w-10 h-10 rounded-2xl overflow-hidden flex items-center justify-center shrink-0">
                  <img
                    src="/logo.svg"
                    alt="Restaurant Logo"
                    className="w-full h-full object-contain"
                  />
                </div>
                <div className="min-w-0 flex-1">
                  <h1 className="font-extrabold font-display text-neutral-900 dark:text-neutral-100 text-base tracking-tight leading-tight truncate">
                    GuruKripa Dhaba
                  </h1>
                  <div className="flex items-center gap-1.5 text-xs text-neutral-500 dark:text-neutral-400 mt-0.5 min-w-0">
                    <span className="font-bold text-neutral-800 dark:text-neutral-200 bg-neutral-100 dark:bg-white/10 px-2 py-0.5 rounded-md text-[11px] truncate max-w-[120px] sm:max-w-none shrink-0 tabular-nums">
                      Table {table.table_number}
                    </span>
                    {table.section && (
                      <span className="text-neutral-500 dark:text-neutral-400 font-medium truncate min-w-0">
                        {table.section}
                      </span>
                    )}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1.5 shrink-0">
                {/* Cart Button */}
                <button
                  onClick={() => router.push(`/table/${token}/checkout`)}
                  className="relative w-9 h-9 rounded-full bg-neutral-100 dark:bg-white/10 text-neutral-700 dark:text-neutral-200 flex items-center justify-center hover:bg-neutral-200 dark:hover:bg-white/15 transition-colors cursor-pointer touch-tactile active:scale-90"
                  aria-label="View Cart"
                >
                  <ShoppingCart size={17} weight="bold" />
                  {count > 0 && (
                    <span className="absolute -top-1 -right-1 bg-[#c21807] text-white text-[10px] font-black w-4.5 h-4.5 rounded-full flex items-center justify-center tabular-nums shadow-xs animate-pop-in">
                      {count}
                    </span>
                  )}
                </button>

                {/* Account & Orders View */}
                <AccountButton onClick={() => setAccountOpen((v) => !v)} />

                {/* Theme Toggle Button */}
                <button
                  onClick={toggleTheme}
                  className="w-9 h-9 rounded-full bg-neutral-100 dark:bg-white/10 text-neutral-600 dark:text-neutral-300 flex items-center justify-center hover:bg-neutral-200 dark:hover:bg-white/15 transition-colors cursor-pointer touch-tactile active:scale-90"
                  aria-label="Toggle light and dark theme"
                >
                  {isDark ? (
                    <Sun size={17} weight="bold" className="text-amber-400" />
                  ) : (
                    <Moon size={17} weight="bold" />
                  )}
                </button>
              </div>
            </div>

            {/* Search Bar */}
            {!accountOpen && (
              <>
            <div className="mt-3 relative">
              <div className="absolute inset-y-0 left-0 pl-3.5 flex items-center pointer-events-none text-neutral-400 dark:text-neutral-500">
                <MagnifyingGlass size={16} weight="bold" />
              </div>
              <input
                ref={searchInputRef}
                type="text"
                className="w-full bg-neutral-100/90 dark:bg-white/5 hover:bg-neutral-100 dark:hover:bg-white/10 border border-transparent focus:border-[#c21807] dark:focus:border-[#ea580c] focus:bg-white dark:focus:bg-[#1a1e27] rounded-xl pl-9 pr-9 py-2.5 text-base sm:text-sm font-medium text-neutral-900 dark:text-neutral-100 placeholder:text-neutral-400 dark:placeholder:text-neutral-500 focus:outline-none focus:ring-3 focus:ring-[#c21807]/15 transition-all"
                placeholder="Search for dishes, starters, breads..."
                value={search}
                onChange={(e) => setSearch(e.target.value)}
              />
              {search && (
                <button
                  onClick={() => {
                    setSearch("");
                    searchInputRef.current?.focus();
                  }}
                  className="absolute inset-y-0 right-0 pr-3 flex items-center text-neutral-400 hover:text-neutral-700 dark:hover:text-neutral-200 transition-colors cursor-pointer"
                  aria-label="Clear search"
                >
                  <X size={16} weight="bold" />
                </button>
              )}
            </div>

            {/* Offline / Kitchen Closed Restaurant Banner */}
            {isOfflineOrUnavailable ? (
              <div className="mt-2.5 px-3 py-2 rounded-xl bg-amber-50 dark:bg-amber-950/40 border border-amber-200/80 dark:border-amber-800/40 flex items-start gap-2.5 text-xs">
                <span className="w-2 h-2 rounded-full bg-amber-500 mt-1 shrink-0 animate-pulse" />
                <div className="flex-1 min-w-0">
                  <div className="font-bold text-amber-900 dark:text-amber-200 text-[11px] uppercase tracking-wide">
                    Ordering Unavailable (Restaurant Offline)
                  </div>
                  <p className="text-[11px] text-amber-800/90 dark:text-amber-300/80 leading-relaxed mt-0.5">
                    Our restaurant system is currently offline and cannot receive digital orders. Please call staff to place your order directly.
                  </p>
                </div>
                {table.restaurant_phone ? (
                  <a
                    href={`tel:${table.restaurant_phone}`}
                    className="px-2.5 py-1 rounded-lg bg-amber-200/80 dark:bg-amber-900/60 text-amber-950 dark:text-amber-100 font-bold text-[10px] shrink-0 hover:bg-amber-300 transition-colors"
                  >
                    Call Staff
                  </a>
                ) : null}
              </div>
            ) : isKitchenClosed ? (
              <div className="mt-2.5 px-3 py-2 rounded-xl bg-red-50 dark:bg-red-950/40 border border-red-200/80 dark:border-red-800/40 flex items-start gap-2.5 text-xs">
                <span className="w-2 h-2 rounded-full bg-red-500 mt-1 shrink-0" />
                <div className="flex-1 min-w-0">
                  <div className="font-bold text-red-900 dark:text-red-200 text-[11px] uppercase tracking-wide">
                    Kitchen Closed • Ordering Paused
                  </div>
                  <p className="text-[11px] text-red-800/90 dark:text-red-300/80 leading-relaxed mt-0.5">
                    The kitchen is not accepting new digital orders right now. Please check with our floor staff for assistance.
                  </p>
                </div>
                {table.restaurant_phone ? (
                  <a
                    href={`tel:${table.restaurant_phone}`}
                    className="px-2.5 py-1 rounded-lg bg-red-200/80 dark:bg-red-900/60 text-red-950 dark:text-red-100 font-bold text-[10px] shrink-0 hover:bg-red-300 transition-colors"
                  >
                    Call Staff
                  </a>
                ) : null}
              </div>
            ) : null}

            {/* Veg / Non-Veg Filter Chips */}
            <div className="flex items-center gap-2 mt-3 pt-2 border-t border-neutral-100 dark:border-white/5 overflow-x-auto no-scrollbar touch-pan-x">
              <button
                onClick={() => setFilterType("all")}
                className={`text-xs font-bold px-3 py-1.5 rounded-lg border transition-all shrink-0 cursor-pointer touch-tactile active:scale-95 ${
                  filterType === "all"
                    ? "bg-neutral-900 dark:bg-neutral-100 text-white dark:text-neutral-950 border-neutral-900 dark:border-neutral-100 shadow-xs"
                    : "bg-white dark:bg-[#1f232b] text-neutral-600 dark:text-neutral-300 border-neutral-200 dark:border-white/10 hover:bg-neutral-50 dark:hover:bg-white/5"
                }`}
              >
                All Items
              </button>

              <button
                onClick={() => setFilterType(filterType === "veg" ? "all" : "veg")}
                className={`text-xs font-bold px-3 py-1.5 rounded-lg border flex items-center gap-1.5 transition-all shrink-0 cursor-pointer touch-tactile active:scale-95 ${
                  filterType === "veg"
                    ? "bg-emerald-50 dark:bg-emerald-950/60 text-emerald-800 dark:text-emerald-300 border-emerald-500 shadow-xs ring-1 ring-emerald-500"
                    : "bg-white dark:bg-[#1f232b] text-neutral-600 dark:text-neutral-300 border-neutral-200 dark:border-white/10 hover:bg-neutral-50 dark:hover:bg-white/5"
                }`}
              >
                <span className="w-3.5 h-3.5 rounded-xs border-2 border-emerald-600 dark:border-emerald-400 flex items-center justify-center">
                  <span className="w-1.5 h-1.5 rounded-full bg-emerald-600 dark:bg-emerald-400" />
                </span>
                Veg Only
              </button>

              <button
                onClick={() =>
                  setFilterType(filterType === "non-veg" ? "all" : "non-veg")
                }
                className={`text-xs font-bold px-3 py-1.5 rounded-lg border flex items-center gap-1.5 transition-all shrink-0 cursor-pointer touch-tactile active:scale-95 ${
                  filterType === "non-veg"
                    ? "bg-rose-50 dark:bg-rose-950/60 text-rose-800 dark:text-rose-300 border-rose-500 shadow-xs ring-1 ring-rose-500"
                    : "bg-white dark:bg-[#1f232b] text-neutral-600 dark:text-neutral-300 border-neutral-200 dark:border-white/10 hover:bg-neutral-50 dark:hover:bg-white/5"
                }`}
              >
                <span className="w-3.5 h-3.5 rounded-xs border-2 border-rose-600 dark:border-rose-400 flex items-center justify-center">
                  <span className="w-1.5 h-1.5 rounded-full bg-rose-600 dark:bg-rose-400" />
                </span>
                Non-Veg
              </button>
            </div>
              </>
            )}
          </div>
        </header>
      </div>

      {/* 3. Main Content: Inline Account View or Dishes Feed */}
      {accountOpen ? (
        <main className="w-full max-w-2xl mx-auto p-4 space-y-4 flex-1">
          <button
            type="button"
            onClick={() => setAccountOpen(false)}
            className="inline-flex items-center gap-1.5 text-xs font-extrabold text-neutral-600 dark:text-neutral-300 hover:text-neutral-900 dark:hover:text-white px-3 py-1.5 rounded-full bg-white dark:bg-white/5 border border-neutral-200/80 dark:border-white/10 cursor-pointer touch-tactile"
          >
            <span>← Back to Menu</span>
          </button>
          <CustomerAccountDrawer
            isOpen={true}
            inline
            onClose={() => setAccountOpen(false)}
            tableToken={token}
            tableId={table.id}
            tableNumber={table.table_number}
          />
        </main>
      ) : (
      <main className="w-full max-w-6xl mx-auto p-4 space-y-6 flex-1">
        {filtered.length === 0 ? (
          <div className="text-center py-20 bg-white dark:bg-[#16181e] rounded-3xl border border-neutral-200/80 dark:border-white/10 p-8 shadow-xs max-w-lg mx-auto">
            <div className="w-16 h-16 rounded-full bg-orange-50 dark:bg-white/5 text-orange-500 dark:text-orange-400 flex items-center justify-center mx-auto mb-3">
              <BowlFood size={32} weight="duotone" />
            </div>
            <h2 className="text-base font-bold text-neutral-900 dark:text-neutral-100">
              No dishes found
            </h2>
            <p className="text-xs text-neutral-500 dark:text-neutral-400 mt-1 max-w-xs mx-auto">
              We couldn't find any dishes matching your current search or diet
              filter.
            </p>
            <button
              onClick={() => {
                setSearch("");
                setFilterType("all");
              }}
              className="mt-4 px-4 py-2 bg-orange-50 dark:bg-orange-950/40 text-orange-600 dark:text-orange-300 hover:bg-orange-100 dark:hover:bg-orange-950/60 rounded-xl text-xs font-bold transition-colors cursor-pointer"
            >
              Reset Filters
            </button>
          </div>
        ) : (
          groupedSections.map((section, idx) => (
            <div
              key={section.category ? section.category.id : `group-${idx}`}
              id={section.category ? `menu-cat-${section.category.id}` : undefined}
              className="space-y-3 sm:space-y-4 scroll-mt-36"
            >
              {section.category && (
                <div className="pt-2">
                  <h2 className="text-base sm:text-lg font-extrabold font-display text-neutral-900 dark:text-neutral-100 tracking-tight truncate min-w-0">
                    {section.category.name}
                  </h2>
                </div>
              )}

              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 sm:gap-4">
                {section.items.map((item, itemIdx) => {
                  const qty = getQty(item.id);
                  return (
                    <div
                      key={item.id}
                      className={`group bg-white dark:bg-[#16181e] rounded-2xl sm:rounded-3xl border border-neutral-200/70 dark:border-white/10 p-4 pb-5 flex items-start justify-between gap-3 sm:gap-4 shadow-xs double-bezel transition-all duration-300 hover:bg-neutral-50/70 dark:hover:bg-white/3 animate-fade-in-up ${
                        itemIdx < 6 ? `stagger-${Math.min(itemIdx + 1, 6)}` : ""
                      }`}
                    >
                      {/* Left: Metadata & Pricing */}
                      <div className="flex-1 min-w-0 pr-1">
                        {/* Veg / Non-Veg Indicator */}
                        <div className="flex items-center gap-2 mb-1.5">
                          <span
                            className={`w-3.5 h-3.5 rounded-xs border-2 flex items-center justify-center shrink-0 ${
                              item.is_veg
                                ? "border-emerald-600 dark:border-emerald-400"
                                : "border-rose-600 dark:border-rose-400"
                            }`}
                            title={
                              item.is_veg ? "Vegetarian" : "Non-Vegetarian"
                            }
                          >
                            <span
                              className={`w-1.5 h-1.5 rounded-full ${
                                item.is_veg
                                  ? "bg-emerald-600 dark:bg-emerald-400"
                                  : "bg-rose-600 dark:bg-rose-400"
                              }`}
                            />
                          </span>
                          <span
                            className={`text-[10px] font-extrabold uppercase tracking-wide ${
                              item.is_veg
                                ? "text-emerald-700 dark:text-emerald-400"
                                : "text-rose-700 dark:text-rose-400"
                            }`}
                          >
                            {item.is_veg ? "Veg" : "Non-Veg"}
                          </span>
                        </div>

                        {/* Dish Name */}
                        <h3 className="font-bold font-display text-[15px] text-neutral-900 dark:text-neutral-100 leading-snug tracking-tight line-clamp-2 break-words">
                          {item.name}
                        </h3>

                        {/* Price */}
                        <div className="mt-1 flex items-baseline gap-1.5">
                          <span className="font-extrabold text-neutral-900 dark:text-neutral-100 text-sm tabular-nums">
                            {fmt(item.base_price_paise)}
                          </span>
                        </div>

                        {/* Description */}
                        {item.description && (
                          <p className="text-xs text-neutral-500 dark:text-neutral-400 line-clamp-2 break-words mt-1.5 leading-relaxed">
                            {item.description}
                          </p>
                        )}
                      </div>

                      {/* Right: Food Image with Overlapping Add Stepper */}
                      <div className="relative shrink-0 flex flex-col items-center mb-2">
                        <div className="w-24 h-22 min-[360px]:w-28 min-[360px]:h-24 sm:w-30 sm:h-26 rounded-2xl overflow-hidden bg-neutral-100 dark:bg-white/5 border border-neutral-100 dark:border-white/10 shadow-2xs relative">
                          {item.image_url ? (
                            <img
                              src={item.image_url}
                              alt={item.name}
                              className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-500 ease-[cubic-bezier(0.16,1,0.3,1)]"
                              loading="lazy"
                            />
                          ) : (
                            <div className="w-full h-full flex flex-col items-center justify-center text-neutral-400 bg-neutral-50 dark:bg-white/3">
                              <BowlFood
                                size={28}
                                weight="duotone"
                                className="text-neutral-400 dark:text-neutral-500"
                              />
                              <span className="text-[10px] font-medium text-neutral-400 dark:text-neutral-500 mt-1">
                                Kitchen Fresh
                              </span>
                            </div>
                          )}
                        </div>

                        {/* Overlapping Action Button */}
                        <div className="absolute -bottom-2.5 inset-x-2 flex justify-center">
                          {qty === 0 ? (
                            <button
                              disabled={!isTableSeated}
                              onClick={() => {
                                if (!isTableSeated) {
                                  dynaura.warning(getOrderingDisabledReason());
                                  return;
                                }
                                add(item);
                              }}
                              title={!isTableSeated ? getOrderingDisabledReason().title : undefined}
                              className={`w-full max-w-[100px] ${
                                !isTableSeated
                                  ? 'bg-neutral-100 dark:bg-white/10 text-neutral-500 dark:text-neutral-400 border-neutral-300/80 dark:border-white/10 cursor-not-allowed'
                                  : 'bg-white dark:bg-[#20242d] hover:bg-neutral-50 dark:hover:bg-[#272c37] text-emerald-700 dark:text-emerald-400 border-neutral-200/90 dark:border-white/15 cursor-pointer'
                              } active:scale-90 border font-extrabold text-xs uppercase py-1.5 rounded-xl shadow-md transition-all flex items-center justify-center gap-1 touch-tactile`}
                              aria-label={`Add ${item.name} to cart`}
                            >
                              <span>ADD</span>
                              <Plus
                                size={12}
                                weight="bold"
                                className={!isTableSeated ? "text-neutral-400" : "text-emerald-500 dark:text-emerald-400"}
                              />
                            </button>
                          ) : (
                            <div className="w-full max-w-[100px] bg-emerald-600 dark:bg-emerald-600 text-white rounded-xl py-1 px-2 shadow-md flex items-center justify-between border border-emerald-700 dark:border-emerald-500 transition-all animate-pop-in">
                              <button
                                onClick={() => update(item.id, qty - 1)}
                                className="font-black p-1 hover:opacity-80 active:scale-80 transition-transform cursor-pointer touch-tactile"
                                aria-label="Decrease quantity"
                              >
                                <Minus size={12} weight="bold" />
                              </button>
                              <span className="text-xs font-extrabold tabular-nums select-none">
                                {qty}
                              </span>
                              <button
                                disabled={!isTableSeated}
                                onClick={() => {
                                  if (!isTableSeated) {
                                    dynaura.warning(getOrderingDisabledReason());
                                    return;
                                  }
                                  add(item);
                                }}
                                className="font-black p-1 hover:opacity-80 active:scale-80 transition-transform cursor-pointer touch-tactile"
                                aria-label="Increase quantity"
                              >
                                <Plus size={12} weight="bold" />
                              </button>
                            </div>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          ))
        )}
      </main>
      )}

      {/* 4. Floating Browse Menu Button */}
      {!accountOpen && !isMenuDrawerOpen && (
        <div
          className={`fixed right-4 z-20 animate-slide-up-spring ${
            count > 0
              ? "bottom-[calc(5.5rem+env(safe-area-inset-bottom))]"
              : "bottom-[calc(1.25rem+env(safe-area-inset-bottom))]"
          }`}
        >
          <button
            onClick={() => setIsMenuDrawerOpen(true)}
            className="bg-neutral-900/95 dark:bg-[#20242d]/95 hover:bg-neutral-900 dark:hover:bg-[#272c37] text-white px-4 py-2.5 rounded-full text-xs font-bold shadow-xl flex items-center gap-2 border border-neutral-800 dark:border-white/15 backdrop-blur-md active:scale-95 transition-all cursor-pointer touch-tactile"
            aria-label="Open menu category drawer"
          >
            <ListDashes size={16} weight="bold" />
            <span>Menu</span>
          </button>
        </div>
      )}

      {/* Menu Category Modal / Bottom Sheet */}
      {isMenuDrawerOpen && (
        <div
          onClick={() => setIsMenuDrawerOpen(false)}
          className="fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-black/60 backdrop-blur-xs p-0 sm:p-4 animate-fade-in"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="bg-white dark:bg-[#16181e] w-full sm:max-w-sm rounded-t-3xl sm:rounded-3xl p-5 pb-[calc(1.25rem+env(safe-area-inset-bottom))] sm:pb-5 shadow-2xl border border-neutral-100 dark:border-white/10 max-h-[85dvh] sm:max-h-[70dvh] flex flex-col animate-slide-up-spring double-bezel"
          >
            <div className="flex items-center justify-between pb-3 border-b border-neutral-100 dark:border-white/10">
              <h3 className="font-extrabold font-display text-neutral-900 dark:text-neutral-100 text-sm">
                Jump to Category
              </h3>
              <button
                onClick={() => setIsMenuDrawerOpen(false)}
                className="w-7 h-7 rounded-full bg-neutral-100 dark:bg-white/10 text-neutral-600 dark:text-neutral-300 flex items-center justify-center hover:bg-neutral-200 dark:hover:bg-white/20 transition-colors cursor-pointer touch-tactile active:scale-90"
                aria-label="Close category drawer"
              >
                <X size={14} weight="bold" />
              </button>
            </div>
            <div className="py-2 overflow-y-auto space-y-1 divide-y divide-neutral-50 dark:divide-white/5 flex-1">
              <button
                onClick={() => scrollToCategory(null)}
                className="w-full py-2.5 px-3 rounded-xl flex items-center justify-between gap-2 text-left hover:bg-neutral-50 dark:hover:bg-white/5 transition-colors cursor-pointer touch-tactile active:scale-[0.98]"
              >
                <span className="font-bold text-xs text-neutral-800 dark:text-neutral-200 truncate min-w-0">
                  All Dishes
                </span>
              </button>
              {activeCategories.map((c) => (
                <button
                  key={c.id}
                  onClick={() => scrollToCategory(c.id)}
                  className="w-full py-2.5 px-3 rounded-xl flex items-center justify-between gap-2 text-left hover:bg-neutral-50 dark:hover:bg-white/5 transition-colors cursor-pointer touch-tactile active:scale-[0.98]"
                >
                  <span className="font-bold text-xs text-neutral-800 dark:text-neutral-200 truncate min-w-0">
                    {c.name}
                  </span>
                </button>
              ))}
            </div>
          </div>
        </div>
      )}

      {/* 5. Floating Bottom Cart Bar */}
      {!accountOpen && count > 0 && (
        <aside
          aria-label="Cart summary"
          className="fixed bottom-0 left-0 right-0 px-4 pb-[calc(1rem+env(safe-area-inset-bottom))] z-40 pointer-events-none animate-slide-up-spring"
        >
          <div className="max-w-md mx-auto pointer-events-auto">
            <button
              onClick={() => router.push(`/table/${token}/checkout`)}
              className="w-full bg-emerald-600 hover:bg-emerald-700 active:scale-[0.98] text-white rounded-2xl py-3.5 px-4 flex items-center justify-between gap-3 shadow-2xl shadow-emerald-950/30 border border-emerald-500/40 transition-all cursor-pointer touch-tactile"
            >
              <div className="flex items-center gap-3 min-w-0">
                <div className="bg-emerald-700 text-white text-xs font-black px-2.5 py-1 rounded-lg tabular-nums shrink-0">
                  {count} {count === 1 ? "ITEM" : "ITEMS"}
                </div>
                <div className="text-left min-w-0">
                  <div className="font-black text-sm leading-tight tabular-nums">
                    {fmt(total)}
                  </div>
                  <div className="text-[10px] text-emerald-100 font-medium truncate">
                    plus taxes
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1.5 font-extrabold text-sm tracking-wide shrink-0">
                <span>View Cart</span>
                <ArrowRight size={16} weight="bold" />
              </div>
            </button>
          </div>
        </aside>
      )}
    </div>
  );
}
