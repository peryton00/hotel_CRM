import { signal } from '@angular/core';
import { describe, expect, it } from 'vitest';
import { Order } from '../../../core/models/order.model';
import { OrderQueueComponent } from './order-queue.component';

describe('multi-round settlement', () => {
  const queue = OrderQueueComponent.prototype;
  const round = (id: string, minute: number, amount: number): Order => ({
    id,
    orderNumber: id,
    restaurantSlug: 'test',
    customerName: '',
    customerPhone: '',
    discountAmount: 0,
    taxAmount: 0,
    cgstAmount: 0,
    sgstAmount: 0,
    updatedAt: new Date(minute * 60000).toISOString(),
    timeline: [],
    seatingSessionId: 'same-visit',
    createdAt: new Date(minute * 60000).toISOString(),
    subtotal: amount,
    totalAmount: amount,
    items: [],
    status: 'ACCEPTED',
    paymentStatus: 'UNPAID',
  });

  it('rounds a session with two taxed rounds down to the next ten rupees once', () => {
    const component = Object.create(queue);
    const restaurant = () => ({
      taxSettings: { cgstRate: 2.5, sgstRate: 2.5, serviceChargeRate: 0 },
    });
    Object.assign(component, {
      restaurant,
      dataService: { restaurant },
      settleDiscountMode: signal('CUSTOM'),
      selectedCouponCode: signal(''),
      customDiscountRupees: signal(0),
    });
    const first = { ...round('first', 1, 320), taxAmount: 16, totalAmount: 336 };
    const second = { ...round('second', 2, 340), taxAmount: 17, totalAmount: 357 };
    const session = { ...first, subtotal: 660, sessionRounds: [first, second] };
    component.applyRoundOffDiscount(session);
    expect(component.getSettlementTotal(session)).toBe(690);
  });

  it('restores a sparse share and checks paid paise against each round', () => {
    const c = Object.create(queue);
    const order = round('a', 1, 10.01);
    const parts = [
      {
        orderId: 'a',
        splitIndex: 2,
        splitTotalCount: 2,
        paymentStatus: 'UNPAID',
        totalAmount: 10.01,
      },
    ];
    c.mock = { splitBills: () => parts };
    expect(c.remainingSplit(order)).toBe(10.01);
    expect(c.settlementFullyPaid(order)).toBe(false);
    parts[0].paymentStatus = 'PAID';
    expect(c.remainingSplit(order)).toBe(0);
    expect(c.settlementFullyPaid(order)).toBe(true);
    parts[0].totalAmount = 10;
    expect(c.settlementFullyPaid(order)).toBe(false);
  });

  it('quotes one capped coupon for the whole session before splitting', () => {
    const component = Object.create(queue);
    Object.assign(component, {
      restaurant: () => ({ taxSettings: { cgstRate: 2.5, sgstRate: 2.5, serviceChargeRate: 2 } }),
      settleDiscountMode: signal('COUPON'),
      selectedCouponCode: signal('SAVE'),
      activeCoupons: () => [
        {
          code: 'SAVE',
          discountType: 'PERCENTAGE',
          discountValue: 10,
          minOrderValue: 600,
          maxDiscountAmount: 50,
        },
      ],
      splitCount: () => 3,
    });
    const rounds = [round('a', 1, 320), round('b', 2, 340)];
    const session = { ...rounds[0], subtotal: 660, sessionRounds: rounds };
    expect(component.getEffectiveDiscount(session)).toBe(50);
    expect(component.getSettlementTax(session)).toBe(30.5);
    expect(component.getSettlementTotal(session)).toBe(654);
    const shares = [0, 1, 2].map((index) =>
      Math.round(component.getEqualSplitPartAmount(session, index) * 100),
    );
    expect(shares.reduce((a, b) => a + b, 0)).toBe(65400);
  });

  it('keeps a missed balance and a later visit separately payable after a split', () => {
    const paid = {
      ...round('first', 1, 861),
      status: 'COMPLETED',
      paymentStatus: 'PAID',
      isSplit: true,
      settledAt: new Date(5 * 60000).toISOString(),
    } as Order;
    const second = round('second', 2, 63);
    const third = round('third', 6, 294);
    const groups = queue.groupOrdersIntoSessions([third, paid, second]);
    expect(groups.find((group) => group.primaryOrder.id === third.id)?.grandTotal).toBe(294);
    expect(groups.find((group) => group.primaryOrder.id === second.id)?.grandTotal).toBe(63);
    expect(groups).toHaveLength(3);
  });

  it('groups open rounds and previews the same paise allocation as the order ledger', () => {
    const rounds = [round('first', 1, 10), round('second', 2, 10)];
    expect(queue.groupOrdersIntoSessions(rounds)).toHaveLength(1);
    const amounts = [0, 1, 2].map((i) =>
      queue.getEqualSplitPartAmount.call(
        {
          splitCount: () => 3,
          getEffectiveDiscount: () => 0,
          selectedCouponCode: () => '',
        } as unknown as OrderQueueComponent,
        { ...rounds[0], sessionRounds: rounds },
        i,
      ),
    );
    expect(amounts).toEqual([6.67, 6.67, 6.66]);
  });
});
