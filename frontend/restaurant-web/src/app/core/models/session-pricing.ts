import { Order } from './order.model';

type Rates = { cgstRate?: number; sgstRate?: number; serviceChargeRate?: number };

export function sessionPrice(order: Order, discount: number, rates?: Rates, coupon = '') {
  const rounds = order.sessionRounds ?? [order];
  const original = rounds.reduce((sum, r) => sum + Math.round((r.discountAmount || 0) * 100), 0);
  const requested = Math.round(discount * 100);
  const changed =
    requested !== original || !!coupon || (rounds.length === 1 && !!order.appliedCouponCode);
  if (!changed) {
    return rounds.map((round) => ({
      round,
      discount: round.discountAmount || 0,
      tax: round.taxAmount,
      service: round.serviceChargeAmount || 0,
      total: round.totalAmount,
    }));
  }
  const subtotal = rounds.reduce((sum, r) => sum + Math.round(r.subtotal * 100), 0);
  if (!subtotal) return [];
  const rate = (rates?.cgstRate ?? 2.5) + (rates?.sgstRate ?? 2.5);
  const tax = Math.round(((subtotal - requested) * rate) / 100);
  const service = Math.round((subtotal * (rates?.serviceChargeRate ?? 0)) / 100);
  const payable = Math.round((subtotal - requested + tax + service) / 100) * 100;
  let start = 0;
  return [...rounds]
    .sort((a, b) => a.id.localeCompare(b.id))
    .map((round) => {
      const end = start + Math.round(round.subtotal * 100);
      // Match SQLite's cumulative integer division even on large bills.
      const portion = (amount: number) => {
        const value = BigInt(amount);
        const base = BigInt(subtotal);
        return Number((value * BigInt(end)) / base - (value * BigInt(start)) / base) / 100;
      };
      const entry = {
        round,
        discount: portion(requested),
        tax: portion(tax),
        service: portion(service),
        total: portion(payable),
      };
      start = end;
      return entry;
    });
}

export function roundDownDiscount(order: Order, current: number, rates?: Rates) {
  const payable = (paise: number) =>
    sessionPrice(order, paise / 100, rates).reduce((sum, r) => sum + Math.round(r.total * 100), 0);
  let low = Math.round(current * 100);
  const gross = payable(low);
  const target = Math.floor(gross / 1000) * 1000;
  let high = Math.round(order.subtotal * 100);
  if (!target || target === gross || payable(high) > target) return current;
  while (low < high) {
    const mid = Math.floor((low + high) / 2);
    if (payable(mid) > target) low = mid + 1;
    else high = mid;
  }
  return low / 100;
}
