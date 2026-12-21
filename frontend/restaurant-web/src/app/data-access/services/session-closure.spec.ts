import { signal } from '@angular/core';
import { describe, it, expect, vi } from 'vitest';
import { RestaurantDataService } from './restaurant-data.service';

describe('confirmed visit closure', () => {
  function fixture() {
    const paid = {
      id: 'first',
      tableId: 't',
      seatingSessionId: 'visit',
      status: 'COMPLETED',
      paymentStatus: 'PAID',
      customerPhone: '9876543210',
    };
    const table = {
      id: 't',
      status: 'OCCUPIED',
      currentSeatingSessionId: 'visit',
      activeOrderId: 'first',
      assignedStaffId: 'server',
      orderingEnabled: true,
    };
    const pos = Object.assign(Object.create(RestaurantDataService.prototype), {
      orders: signal([paid]),
      tables: signal([table]),
      saveLocal: vi.fn(),
      refreshTables: vi.fn(),
      loadCustomers: vi.fn(),
      sendSettlementMessages: vi.fn(),
    });
    return { pos, paid, table };
  }
  it('retains a partially paid visit and releases it only after the final round', () => {
    const { pos, paid, table } = fixture();
    const second = { ...paid, id: 'second' };
    pos.orders.set([paid, { ...second, paymentStatus: 'PARTIALLY_PAID', status: 'PREPARING' }]);
    pos.finishPaidVisit(paid);
    expect(pos.tables()[0]).toEqual(table);
    expect(pos.sendSettlementMessages).not.toHaveBeenCalled();
    pos.orders.set([paid, second]);
    pos.finishPaidVisit(second);
    expect(pos.tables()[0]).toEqual({
      ...table,
      status: 'AVAILABLE',
      activeOrderId: undefined,
      currentSeatingSessionId: undefined,
      assignedStaffId: undefined,
    });
    expect(pos.saveLocal).toHaveBeenCalledWith('tables', pos.tables());
    expect(pos.refreshTables).toHaveBeenCalledOnce();
    expect(pos.loadCustomers).toHaveBeenCalledOnce();
    expect(pos.sendSettlementMessages).toHaveBeenCalledOnce();
  });
  it('leaves a new seating untouched on a late payment response', () => {
    const { pos, paid, table } = fixture();
    const fresh = { ...table, currentSeatingSessionId: 'new', activeOrderId: 'next' };
    pos.tables.set([fresh]);
    pos.finishPaidVisit(paid);
    expect(pos.tables()[0]).toEqual(fresh);
  });
});
