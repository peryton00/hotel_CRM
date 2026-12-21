import { Component, inject, computed, signal } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { RestaurantDataService } from '../../../data-access/services/restaurant-data.service';
import { ApiClientService } from '../../../data-access/api/api-client.service';
import { CurrencyInrPipe } from '../../../shared/pipes/currency-inr.pipe';
import { SkeletonLoaderComponent } from '../../../shared/components/loading/skeleton-loader.component';
import { LoadingButtonDirective } from '../../../shared/components/loading/loading-button.directive';
import { EmptyStateComponent } from '../../../shared/components/empty-state/empty-state.component';
import { ToastService } from '../../../core/services/toast.service';
import {
  calculateFinancialSummary,
  calculateOrderTypeBreakdown,
  calculateCogsSummary,
  calculateWastageSummary,
  getOrderFulfillmentTimestamp,
  getRefundCompletionTimestamp,
} from '../../../core/utils/financial.utils';
import {
  computeDateRange,
  isTimestampInRange,
  formatLocalDate,
  DateRangePreset,
  DateRangeFilter,
} from '../../../core/utils/date-range.utils';
import { generateIdempotencyKey } from '../../../core/utils/idempotency.util';

export type WastageReasonType =
  'SPOILAGE' | 'EXPIRY' | 'SPILLAGE' | 'PREPARATION_WASTE' | 'QUALITY_REJECTION' | 'OTHER';

export type ReportViewTab =
  | 'overview'
  | 'revenue'
  | 'cogs'
  | 'wastage'
  | 'staff'
  | 'closing'
  | 'expenses'
  | 'cash_drawer'
  | 'pnl';

interface ExpenseDto {
  id: string;
  restaurant_id: string;
  category: string;
  description: string;
  amount_paise: number;
  payment_method: string;
  expense_date: string;
  vendor_name?: string | null;
  reference_number?: string | null;
  recorded_by_staff_id?: string | null;
  created_at: string;
}

interface CashMovementDto {
  id: string;
  session_id: string;
  movement_type: 'CASH_IN' | 'CASH_OUT' | 'SAFE_DROP' | 'PETTY_CASH';
  amount_paise: number;
  reason: string;
  recorded_by_staff_id?: string | null;
  created_at: string;
}

interface CashDrawerSessionDto {
  id: string;
  restaurant_id: string;
  status: 'OPEN' | 'CLOSED';
  opening_float_paise: number;
  cash_sales_paise: number;
  cash_in_paise: number;
  cash_out_paise: number;
  expected_closing_paise: number;
  actual_closing_paise?: number | null;
  discrepancy_paise?: number | null;
  opened_by_staff_id?: string | null;
  closed_by_staff_id?: string | null;
  notes?: string | null;
  opened_at: string;
  closed_at?: string | null;
  movements?: CashMovementDto[];
}

interface PnlReportDto {
  start_date: string;
  end_date: string;
  revenue_paise: number;
  cogs_paise: number;
  wastage_cost_paise: number;
  gross_profit_paise: number;
  gross_margin_percent: number;
  operating_expenses_paise: number;
  expenses_by_category: { category: string; amount_paise: number }[];
  payroll_paid_paise: number;
  net_profit_paise: number;
  net_margin_percent: number;
}

@Component({
  selector: 'app-reports',
  standalone: true,
  imports: [
    CommonModule,
    FormsModule,
    CurrencyInrPipe,
    SkeletonLoaderComponent,
    LoadingButtonDirective,
    EmptyStateComponent,
  ],
  template: `
    <div class="reports-page">
      <!-- Header -->
      <div class="page-header">
        <div>
          <h1 class="heading-display">Reports & Financial Analytics</h1>
          <p class="text-muted">
            Sales performance, food costs (COGS), gross margins, and wastage reports.
          </p>
        </div>

        <div class="header-actions">
          <button class="btn btn-secondary" (click)="openWastageModal()">
            <i class="ph ph-trash"></i>
            <span>Log Wastage</span>
          </button>
          <button
            class="btn btn-secondary"
            [appLoadingButton]="isExporting()"
            loadingText="Exporting..."
            (click)="exportReport()"
          >
            <i class="ph ph-file-csv"></i>
            <span>Export CSV</span>
          </button>
          <button class="btn btn-primary" (click)="printReport()">
            <i class="ph ph-printer"></i>
            <span>Print Report</span>
          </button>
        </div>
      </div>

      <!-- Filter Controls Toolbar -->
      <div class="filter-toolbar">
        <div class="preset-group">
          <span class="filter-label"><i class="ph ph-calendar"></i> Period:</span>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'today'"
            (click)="setPreset('today')"
          >
            Today
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'yesterday'"
            (click)="setPreset('yesterday')"
          >
            Yesterday
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'last_7_days'"
            (click)="setPreset('last_7_days')"
          >
            Last 7 Days
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'last_30_days'"
            (click)="setPreset('last_30_days')"
          >
            Last 30 Days
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'this_month'"
            (click)="setPreset('this_month')"
          >
            This Month
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'previous_month'"
            (click)="setPreset('previous_month')"
          >
            Previous Month
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'custom'"
            (click)="setPreset('custom')"
          >
            Custom Range
          </button>
          <button
            class="preset-btn"
            [class.active]="selectedPreset() === 'all'"
            (click)="setPreset('all')"
          >
            All Time
          </button>
        </div>

        @if (selectedPreset() === 'custom') {
          <div class="custom-range-inputs">
            <div class="date-input-wrap">
              <label>Start Date</label>
              <input
                type="date"
                [ngModel]="customStart()"
                (ngModelChange)="customStart.set($event)"
              />
            </div>
            <div class="date-input-wrap">
              <label>End Date</label>
              <input type="date" [ngModel]="customEnd()" (ngModelChange)="customEnd.set($event)" />
            </div>
          </div>
        }

        <div class="order-type-group">
          <span class="filter-label"><i class="ph ph-fork-knife"></i> Order Type:</span>
          <button
            class="preset-btn"
            [class.active]="orderTypeFilter() === 'ALL'"
            (click)="orderTypeFilter.set('ALL')"
          >
            All
          </button>
          <button
            class="preset-btn"
            [class.active]="orderTypeFilter() === 'DINE_IN'"
            (click)="orderTypeFilter.set('DINE_IN')"
          >
            Dine-In
          </button>
          <button
            class="preset-btn"
            [class.active]="orderTypeFilter() === 'TAKEAWAY'"
            (click)="orderTypeFilter.set('TAKEAWAY')"
          >
            Takeaway
          </button>
        </div>
      </div>

      <!-- Active Range Badge & Validation Error -->
      @if (!dateRange().isValid) {
        <div class="alert-banner alert-danger">
          <i class="ph ph-warning-circle"></i>
          <span>{{ dateRange().errorMessage || 'Invalid date range selected.' }}</span>
        </div>
      } @else {
        <div class="range-info-bar">
          <span class="range-label"
            >Active Window: <strong>{{ dateRange().label }}</strong></span
          >
          <span class="range-summary-pill"
            >{{ filteredOrders().length }} orders, {{ rangeRefunds().length }} refunds,
            {{ rangeMovements().length }} stock movements</span
          >
        </div>
      }

      <!-- Navigation Sub-Tabs to separate data views -->
      <div class="tabs-nav-bar">
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'overview'"
          (click)="activeReportTab.set('overview')"
        >
          <i class="ph ph-squares-four tab-icon"></i>
          <span class="tab-title">Executive Overview</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'revenue'"
          (click)="activeReportTab.set('revenue')"
        >
          <i class="ph ph-chart-line-up tab-icon"></i>
          <span class="tab-title">Sales & Revenue Analytics</span>
          <span class="tab-count-pill">{{ filteredOrders().length }} Orders</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'cogs'"
          (click)="activeReportTab.set('cogs')"
        >
          <i class="ph ph-cooking-pot tab-icon"></i>
          <span class="tab-title">COGS & Recipe Margins</span>
          <span class="tab-count-pill">{{ cogsSummary().itemBreakdown.length }} Items</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'wastage'"
          (click)="activeReportTab.set('wastage')"
        >
          <i class="ph ph-trash tab-icon"></i>
          <span class="tab-title">Inventory Wastage Analysis</span>
          <span class="tab-count-pill">{{ wastageSummary().totalMovementsCount }} Events</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'staff'"
          (click)="activeReportTab.set('staff')"
        >
          <i class="ph ph-users tab-icon"></i>
          <span class="tab-title">Staff Reconciliation</span>
          <span class="tab-count-pill">{{ staffReconciliation().length }} Staff</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'closing'"
          (click)="activeReportTab.set('closing'); loadDailyClosingReport()"
        >
          <i class="ph ph-file-text tab-icon"></i>
          <span class="tab-title">Daily Closing Report</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'expenses'"
          (click)="activeReportTab.set('expenses'); loadExpenses()"
        >
          <i class="ph ph-wallet tab-icon"></i>
          <span class="tab-title">Expenses</span>
          <span class="tab-count-pill">{{ expenses().length }}</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'cash_drawer'"
          (click)="activeReportTab.set('cash_drawer'); loadCashDrawer()"
        >
          <i class="ph ph-cash-register tab-icon"></i>
          <span class="tab-title">Cash Drawer</span>
        </button>
        <button
          class="tab-btn"
          [class.active]="activeReportTab() === 'pnl'"
          (click)="activeReportTab.set('pnl'); loadPnlReport()"
        >
          <i class="ph ph-scales tab-icon"></i>
          <span class="tab-title">P&amp;L Accounting</span>
        </button>
      </div>

      <!-- Financial Metrics: Structured Operational Bands -->
      <div class="metrics-sections-container">
        <!-- Section 1: Revenue & Collections -->
        @if (activeReportTab() === 'overview' || activeReportTab() === 'revenue') {
          <div class="metrics-section">
            <div class="metrics-section-title">
              <i class="ph ph-receipt"></i>
              <span>Revenue & Collections</span>
            </div>
            <div class="kpi-grid">
              <div class="kpi-card">
                <span class="kpi-title">Gross Sales (Billed)</span>
                <span class="kpi-val">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="90px" height="1.5rem" />
                  } @else {
                    {{ grossSales() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="70px" height="0.8rem" />
                  } @else {
                    {{ filteredOrders().length }} orders placed
                  }
                </span>
              </div>

              <div class="kpi-card">
                <span class="kpi-title">Promotional Discounts</span>
                <span class="kpi-val text-crimson">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="70px" height="1.5rem" />
                  } @else {
                    -{{ totalDiscounts() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">Redeemed promotional discounts</span>
              </div>

              <div class="kpi-card">
                <span class="kpi-title">Net Sales</span>
                <span class="kpi-val text-onyx font-bold">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="90px" height="1.5rem" />
                  } @else {
                    {{ netSales() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">Billed sales (net of promotions)</span>
              </div>

              <div class="kpi-card">
                <span class="kpi-title">Collected Revenue</span>
                <span class="kpi-val text-success">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="90px" height="1.5rem" />
                  } @else {
                    {{ collectedRevenue() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="80px" height="0.8rem" />
                  } @else {
                    {{ paidOrdersCount() }} settled orders
                    @if (hasEstimatedSettlements()) {
                      <small class="text-muted">(legacy timestamps)</small>
                    }
                  }
                </span>
              </div>

              <div class="kpi-card">
                <span class="kpi-title">Completed Refunds</span>
                <span class="kpi-val text-crimson">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="70px" height="1.5rem" />
                  } @else {
                    -{{ totalRefunds() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="80px" height="0.8rem" />
                  } @else {
                    {{ completedRefundsCount() }} recorded refunds
                  }
                </span>
              </div>

              <div class="kpi-card highlight-card">
                <span class="kpi-title">Net Collections</span>
                <span
                  class="kpi-val font-extrabold"
                  [class.text-success]="netRevenue() >= 0"
                  [class.text-crimson]="netRevenue() < 0"
                >
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="100px" height="1.6rem" />
                  } @else {
                    {{ netRevenue() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  Collected cash/UPI minus completed refunds
                  @if (hasEstimatedSettlements()) {
                    <small class="text-muted">(legacy timestamps)</small>
                  }
                </span>
              </div>

              <div class="kpi-card">
                <span class="kpi-title">Outstanding Receivables</span>
                <span class="kpi-val text-onyx">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="85px" height="1.5rem" />
                  } @else {
                    {{ outstandingReceivables() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">Unsettled orders & split shares</span>
              </div>
            </div>
          </div>
        }

        <!-- Section 2: Kitchen Food Costs & Margins (COGS) -->
        @if (activeReportTab() === 'overview' || activeReportTab() === 'cogs') {
          <div class="metrics-section">
            <div class="metrics-section-title">
              <i class="ph ph-chart-donut"></i>
              <span>Kitchen Food Costs & Profitability</span>
            </div>
            <div class="kpi-grid grid-3-col">
              <div class="kpi-card">
                <span class="kpi-title">Recipe COGS (Fulfilled)</span>
                <span class="kpi-val text-onyx">
                  @if (isInventoryLoading() || isOrdersLoading()) {
                    <app-skeleton variant="text" width="85px" height="1.5rem" />
                  } @else {
                    {{ cogsSummary().totalCogs | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  @if (isInventoryLoading() || isOrdersLoading()) {
                    <app-skeleton variant="text" width="80px" height="0.8rem" />
                  } @else {
                    {{ cogsSummary().fulfilledPortionsCount }} served/completed portions
                  }
                </span>
              </div>

              <div class="kpi-card highlight-gold">
                <span class="kpi-title">Gross Profit</span>
                <span
                  class="kpi-val font-bold"
                  [class.text-success]="cogsSummary().grossProfit >= 0"
                  [class.text-crimson]="cogsSummary().grossProfit < 0"
                >
                  @if (isInventoryLoading() || isOrdersLoading()) {
                    <app-skeleton variant="text" width="85px" height="1.5rem" />
                  } @else {
                    {{ cogsSummary().grossProfit | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">Net Collections minus COGS</span>
              </div>

              <div class="kpi-card highlight-gold">
                <span class="kpi-title">Gross Margin</span>
                <span
                  class="kpi-val font-bold"
                  [class.text-success]="cogsSummary().grossMarginPercentage >= 40"
                  [class.text-crimson]="cogsSummary().grossMarginPercentage < 40"
                >
                  @if (isInventoryLoading() || isOrdersLoading()) {
                    <app-skeleton variant="text" width="60px" height="1.5rem" />
                  } @else {
                    {{ cogsSummary().grossMarginPercentage }}%
                  }
                </span>
                <span class="kpi-sub">(Gross Profit ÷ Net Collections) × 100</span>
              </div>
            </div>
          </div>
        }

        <!-- Section 3: Tax & Wastage Compliance -->
        @if (activeReportTab() === 'overview' || activeReportTab() === 'wastage') {
          <div class="metrics-section">
            <div class="metrics-section-title">
              <i class="ph ph-scales"></i>
              <span>Taxes & Wastage</span>
            </div>
            <div class="kpi-grid grid-2-col">
              <div class="kpi-card">
                <span class="kpi-title">Total GST Collected</span>
                <span class="kpi-val text-onyx">
                  @if (isOrdersLoading()) {
                    <app-skeleton variant="text" width="80px" height="1.5rem" />
                  } @else {
                    {{ totalTaxCollected() | currencyInr }}
                  }
                </span>
                <span class="kpi-sub"
                  >CGST ({{ restaurant()?.taxSettings?.cgstRate ?? 2.5 }}%) + SGST ({{
                    restaurant()?.taxSettings?.sgstRate ?? 2.5
                  }}%)</span
                >
              </div>

              <div class="kpi-card highlight-crimson">
                <span class="kpi-title">Inventory Wastage</span>
                <span class="kpi-val text-crimson font-bold">
                  @if (isInventoryLoading()) {
                    <app-skeleton variant="text" width="80px" height="1.5rem" />
                  } @else {
                    {{ wastageSummary().totalWastageValue | currencyInr }}
                  }
                </span>
                <span class="kpi-sub">
                  @if (isInventoryLoading()) {
                    <app-skeleton variant="text" width="80px" height="0.8rem" />
                  } @else {
                    {{ wastageSummary().totalMovementsCount }} wastage movements recorded
                  }
                </span>
              </div>
            </div>
          </div>
        }
      </div>

      <!-- Empty State if no records found -->
      @if (
        !isOrdersLoading() &&
        !isInventoryLoading() &&
        filteredOrders().length === 0 &&
        rangeMovements().length === 0
      ) {
        <app-empty-state
          icon="ph-calendar-x"
          title="No Operational Records in Selected Window"
          [message]="
            'There are no orders, refunds, or inventory movements matching the period ' +
            dateRange().label +
            '.'
          "
          actionText="Reset to This Month"
          actionIcon="ph-calendar"
          (actionClick)="setPreset('this_month')"
        />
      }

      <!-- Interactive Graphics & Visual Canvas Section -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'revenue') {
        <div class="charts-double-grid">
          <!-- Canvas 1: Revenue & Order Trajectory Trendline -->
          <div class="panel-box chart-canvas-panel">
            <div class="panel-header">
              <div>
                <h2 class="heading-card">Sales & Collections Trajectory</h2>
                <p class="text-muted text-xs">
                  Periodic trendline of revenue flow across {{ dateRange().label }}
                </p>
              </div>
              <div class="chart-summary-stat">
                <span class="stat-badge-rev">
                  <i class="ph ph-arrow-up-right"></i> {{ grossSales() | currencyInr }}
                </span>
              </div>
            </div>

            @if (isOrdersLoading()) {
              <div style="padding: 24px 0;">
                <app-skeleton variant="chart" height="200px" />
              </div>
            } @else {
              <div class="svg-trend-canvas-wrap">
                <svg viewBox="0 0 640 220" class="trend-canvas-svg" preserveAspectRatio="none">
                  <defs>
                    <linearGradient id="revenueGradient" x1="0%" y1="0%" x2="0%" y2="100%">
                      <stop offset="0%" stop-color="#C21807" stop-opacity="0.32" />
                      <stop offset="100%" stop-color="#C21807" stop-opacity="0.0" />
                    </linearGradient>
                  </defs>

                  <!-- Gridlines -->
                  @for (gl of revenueTrendPoints().gridLines; track gl.y) {
                    <line
                      x1="45"
                      [attr.y1]="gl.y"
                      x2="615"
                      [attr.y2]="gl.y"
                      stroke="var(--color-border)"
                      stroke-width="1"
                      stroke-dasharray="3,3"
                    />
                    <text
                      x="40"
                      [attr.y]="gl.y + 4"
                      font-size="9"
                      fill="var(--color-text-muted)"
                      text-anchor="end"
                    >
                      {{ gl.val >= 1000 ? (gl.val / 1000 | number: '1.0-0') + 'k' : gl.val }}
                    </text>
                  }

                  <!-- Area Fill -->
                  @if (revenueTrendPoints().areaD) {
                    <path [attr.d]="revenueTrendPoints().areaD" fill="url(#revenueGradient)" />
                  }

                  <!-- Path Line -->
                  @if (revenueTrendPoints().pathD) {
                    <path
                      [attr.d]="revenueTrendPoints().pathD"
                      fill="none"
                      stroke="var(--color-crimson)"
                      stroke-width="2.5"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    />
                  }

                  <!-- Data Dots -->
                  @for (p of revenueTrendPoints().points; track p.label) {
                    <circle
                      [attr.cx]="p.x"
                      [attr.cy]="p.y"
                      r="4"
                      fill="var(--color-crimson)"
                      stroke="var(--color-surface)"
                      stroke-width="2"
                    />
                    <text
                      [attr.x]="p.x"
                      [attr.y]="revenueTrendPoints().baselineY + 16"
                      font-size="9"
                      fill="var(--color-text-secondary)"
                      text-anchor="middle"
                    >
                      {{ p.label }}
                    </text>
                  }
                </svg>
              </div>
            }
          </div>

          <!-- Canvas 2: Cost, Margin & Taxes Financial Allocation Graphic -->
          <div class="panel-box chart-canvas-panel">
            <div class="panel-header">
              <div>
                <h2 class="heading-card">Financial Flow & Cost Allocation</h2>
                <p class="text-muted text-xs">
                  Relative proportion of revenue, costs, margins, and operational leaks
                </p>
              </div>
            </div>

            @if (isOrdersLoading() || isInventoryLoading()) {
              <div style="padding: 24px 16px;">
                <app-skeleton variant="stat-card" [count]="3" />
              </div>
            } @else {
              <div class="financial-bars-flow">
                @for (bar of costProfitComparison(); track bar.label) {
                  <div class="flow-bar-row">
                    <div class="flow-bar-head">
                      <span class="flow-label">{{ bar.label }}</span>
                      <div class="flow-val-group">
                        <strong class="flow-val">{{ bar.value | currencyInr }}</strong>
                        <span class="flow-pct">({{ bar.pct }}%)</span>
                      </div>
                    </div>
                    <div class="flow-bar-track">
                      <div
                        class="flow-bar-fill"
                        [style.width.%]="bar.pct"
                        [style.background]="bar.color"
                      ></div>
                    </div>
                    <div class="flow-bar-sub">{{ bar.sub }}</div>
                  </div>
                }
              </div>
            }
          </div>
        </div>
      }

      <!-- Order Type Breakdown: Dine-In vs Takeaway -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'revenue') {
        <div class="panel-box">
          <div class="panel-header">
            <div>
              <h2 class="heading-card">Order Type Operational Performance</h2>
              <p class="text-muted text-xs">
                Comparison between Dine-In table service and Takeaway counter pickup orders.
              </p>
            </div>
          </div>

          <div class="order-types-grid">
            <div class="order-type-card dine-in-card">
              <div class="ot-head">
                <span class="badge-mode">DINE_IN</span>
                <span class="ot-count">{{ orderTypeBreakdown().dineIn.ordersCount }} Orders</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Net Sales Revenue</span>
                <span class="ot-value">{{
                  orderTypeBreakdown().dineIn.netRevenue | currencyInr
                }}</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Gross Order Value</span>
                <span class="ot-sub">{{
                  orderTypeBreakdown().dineIn.grossSales | currencyInr
                }}</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Average Bill</span>
                <span class="ot-sub">{{
                  orderTypeBreakdown().dineIn.averageOrderValue | currencyInr
                }}</span>
              </div>
            </div>

            <div class="order-type-card takeaway-card">
              <div class="ot-head">
                <span class="badge-mode">TAKEAWAY</span>
                <span class="ot-count">{{ orderTypeBreakdown().takeaway.ordersCount }} Orders</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Net Sales Revenue</span>
                <span class="ot-value">{{
                  orderTypeBreakdown().takeaway.netRevenue | currencyInr
                }}</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Gross Order Value</span>
                <span class="ot-sub">{{
                  orderTypeBreakdown().takeaway.grossSales | currencyInr
                }}</span>
              </div>
              <div class="ot-metric">
                <span class="ot-label">Average Bill</span>
                <span class="ot-sub">{{
                  orderTypeBreakdown().takeaway.averageOrderValue | currencyInr
                }}</span>
              </div>
            </div>
          </div>
        </div>
      }

      <!-- Category Breakdown & Payment Methods -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'revenue') {
        <div class="reports-grid">
          <div class="panel-box">
            <h2 class="heading-card">Category Revenue Share</h2>
            <div class="cat-progress-list">
              @for (cat of categoryBreakdown(); track cat.name) {
                <div class="cat-bar-item">
                  <div class="cat-info">
                    <span>{{ cat.name }} ({{ cat.quantity }} sold)</span>
                    <strong>{{ cat.percentage }}% ({{ cat.amount | currencyInr }})</strong>
                  </div>
                  <div class="bar-track">
                    <div
                      class="bar-fill {{ cat.colorClass }}"
                      [style.width.%]="cat.percentage"
                    ></div>
                  </div>
                </div>
              } @empty {
                <div class="empty-state-text text-muted" style="padding: 24px; text-align: center;">
                  No category sales recorded in selected period.
                </div>
              }
            </div>
          </div>

          <div class="panel-box">
            <h2 class="heading-card">Payment Mode Settlement</h2>
            <div class="payment-modes-list">
              @for (mode of paymentBreakdown(); track mode.name) {
                <div class="mode-item">
                  <div class="mode-left">
                    <i class="ph {{ mode.icon }} mode-icon"></i>
                    <div>
                      <strong>{{ mode.name }}</strong>
                      <div class="text-xs text-muted">
                        {{ mode.subtitle }} ({{ mode.count }} settled)
                      </div>
                    </div>
                  </div>
                  <div class="mode-right">
                    <span class="pct">{{ mode.percentage }}%</span>
                    <span class="amt">{{ mode.amount | currencyInr }}</span>
                  </div>
                </div>
              } @empty {
                <div class="empty-state-text text-muted" style="padding: 24px; text-align: center;">
                  No settled payments recorded in selected period.
                </div>
              }
            </div>
          </div>
        </div>
      }

      <!-- COGS and Dish Margin Breakdown -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'cogs') {
        <div class="panel-box">
          <div class="panel-header">
            <div>
              <h2 class="heading-card">Menu Cost of Goods Sold (COGS) & Profit Margins</h2>
              <p class="text-muted text-xs">
                Based on fulfilled orders (SERVED & COMPLETED) and active ingredient recipe
                specifications.
                <span class="badge-status-estimated" style="margin-left: 6px;">
                  <i class="ph ph-info"></i> {{ cogsSummary().costBasisNotice }}
                </span>
                @if (cogsSummary().untrackedOrEstimatedDishesCount > 0) {
                  <span class="badge-warning text-xs" style="margin-left: 6px;">
                    <i class="ph ph-warning"></i>
                    {{ cogsSummary().untrackedOrEstimatedDishesCount }} item(s) estimated / missing
                    recipe
                  </span>
                }
              </p>
            </div>
            <div class="cogs-quick-stats">
              <span class="stat-pill"
                >COGS: <strong>{{ cogsSummary().totalCogs | currencyInr }}</strong></span
              >
              <span class="stat-pill"
                >Gross Profit: <strong>{{ cogsSummary().grossProfit | currencyInr }}</strong></span
              >
              <span class="stat-pill"
                >Margin: <strong>{{ cogsSummary().grossMarginPercentage }}%</strong></span
              >
            </div>
          </div>

          <div class="table-responsive">
            <table class="report-table">
              <thead>
                <tr>
                  <th>Menu Item</th>
                  <th>Category</th>
                  <th class="text-right">Fulfilled Qty</th>
                  <th class="text-right">Unit COGS</th>
                  <th class="text-right">Total Revenue</th>
                  <th class="text-right">Total COGS</th>
                  <th class="text-right">Gross Profit</th>
                  <th class="text-right">Margin %</th>
                  <th>Cost Reliability</th>
                </tr>
              </thead>
              <tbody>
                @for (item of cogsSummary().itemBreakdown; track item.menuItemId) {
                  <tr>
                    <td>
                      <strong>{{ item.name }}</strong>
                    </td>
                    <td>
                      <span class="tag-category">{{ item.category }}</span>
                    </td>
                    <td class="text-right">{{ item.fulfilledQuantity }}</td>
                    <td class="text-right">{{ item.unitCogs | currencyInr }}</td>
                    <td class="text-right">{{ item.revenue | currencyInr }}</td>
                    <td class="text-right">
                      <strong>{{ item.totalCogs | currencyInr }}</strong>
                    </td>
                    <td
                      class="text-right"
                      [class.text-success]="item.grossProfit >= 0"
                      [class.text-crimson]="item.grossProfit < 0"
                    >
                      {{ item.grossProfit | currencyInr }}
                    </td>
                    <td class="text-right font-mono font-bold">{{ item.grossMarginPct }}%</td>
                    <td>
                      @if (item.status === 'VERIFIED') {
                        <span class="badge-status-verified"
                          ><i class="ph ph-check-circle"></i> Verified Recipe</span
                        >
                      } @else if (item.status === 'ESTIMATED_NO_RECIPE') {
                        <span
                          class="badge-status-estimated"
                          title="No recipe found in database; cost estimated at 0"
                          ><i class="ph ph-question"></i> No Recipe</span
                        >
                      } @else {
                        <span
                          class="badge-status-estimated"
                          title="One or more ingredients lack verified purchase cost"
                          ><i class="ph ph-warning"></i> Incomplete Cost</span
                        >
                      }
                    </td>
                  </tr>
                } @empty {
                  <tr>
                    <td colspan="9" class="text-center text-muted" style="padding: 24px;">
                      No fulfilled items recorded in the selected window.
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </div>
      }

      <!-- Inventory Wastage Analysis Section -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'wastage') {
        <div class="panel-box">
          <div class="panel-header">
            <div>
              <h2 class="heading-card">Inventory Wastage Analysis</h2>
              <p class="text-muted text-xs">
                Dedicated stock deduction tracking for spoilage, expiration, spillages, and quality
                rejections.
              </p>
            </div>
            <button class="btn btn-secondary btn-sm" (click)="openWastageModal()">
              <i class="ph ph-plus-circle"></i>
              <span>Record Wastage Event</span>
            </button>
          </div>

          <!-- Wastage Graphic Infographic -->
          <div class="wastage-infographic-grid">
            <div class="donut-chart-box">
              <h3 class="sub-heading" style="margin-bottom: 12px;">Wastage Loss by Cause</h3>
              <div class="donut-wrap">
                <svg viewBox="0 0 160 160" class="donut-svg">
                  @for (slice of wastageDonutSlices(); track slice.reason) {
                    <path
                      [attr.d]="slice.pathD"
                      [attr.fill]="slice.color"
                      stroke="var(--color-surface)"
                      stroke-width="1.5"
                    />
                  }
                  <!-- Donut hole -->
                  <circle cx="80" cy="80" r="38" fill="var(--color-surface)" />
                  <text
                    x="80"
                    y="76"
                    text-anchor="middle"
                    font-size="10"
                    font-weight="700"
                    fill="var(--color-crimson)"
                  >
                    Loss
                  </text>
                  <text
                    x="80"
                    y="92"
                    text-anchor="middle"
                    font-size="11"
                    font-weight="800"
                    fill="var(--color-onyx)"
                  >
                    {{ wastageSummary().totalWastageValue | currencyInr }}
                  </text>
                </svg>

                <div class="donut-legend">
                  @for (item of wastageReasonChart(); track item.reason) {
                    <div class="d-leg-item">
                      <span class="d-dot" [style.background]="item.color"></span>
                      <span class="d-label">{{ item.label }}</span>
                      <strong class="d-val"
                        >{{ item.percentage }}% ({{ item.value | currencyInr }})</strong
                      >
                    </div>
                  }
                </div>
              </div>
            </div>

            <div class="wastage-summary-cards">
              <div class="wastage-kpi">
                <span class="wk-label">Total Wastage Cost</span>
                <span class="wk-val text-crimson">{{
                  wastageSummary().totalWastageValue | currencyInr
                }}</span>
              </div>
              <div class="wastage-kpi">
                <span class="wk-label">Wastage Events</span>
                <span class="wk-val">{{ wastageSummary().totalMovementsCount }}</span>
              </div>
              <div class="wastage-kpi">
                <span class="wk-label">Wasted Ingredients</span>
                <span class="wk-val">{{ wastageSummary().byIngredient.length }} Items</span>
              </div>
            </div>
          </div>

          <div class="wastage-tables-grid">
            <!-- By Ingredient -->
            <div class="sub-table-wrap">
              <h3 class="sub-heading">Wastage by Ingredient</h3>
              <table class="report-table">
                <thead>
                  <tr>
                    <th>Ingredient</th>
                    <th>Category</th>
                    <th class="text-right">Quantity</th>
                    <th class="text-right">Total Cost</th>
                  </tr>
                </thead>
                <tbody>
                  @for (ing of wastageSummary().byIngredient; track ing.ingredientId) {
                    <tr>
                      <td>
                        <strong>{{ ing.ingredientName }}</strong>
                      </td>
                      <td>
                        <span class="tag-category">{{ ing.category }}</span>
                      </td>
                      <td class="text-right">{{ ing.quantity }} {{ ing.unit }}</td>
                      <td class="text-right text-crimson">
                        <strong>{{ ing.totalValue | currencyInr }}</strong>
                      </td>
                    </tr>
                  } @empty {
                    <tr>
                      <td colspan="4" class="text-center text-muted" style="padding: 16px;">
                        No ingredient wastage recorded in this timeframe.
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>

            <!-- By Reason -->
            <div class="sub-table-wrap">
              <h3 class="sub-heading">Wastage by Operational Reason</h3>
              <table class="report-table">
                <thead>
                  <tr>
                    <th>Reason</th>
                    <th class="text-right">Events</th>
                    <th class="text-right">Total Cost</th>
                  </tr>
                </thead>
                <tbody>
                  @for (rs of wastageSummary().byReason; track rs.reason) {
                    <tr>
                      <td>
                        <strong>{{ formatReasonLabel(rs.reason) }}</strong>
                      </td>
                      <td class="text-right">{{ rs.movementCount }}</td>
                      <td class="text-right text-crimson">
                        <strong>{{ rs.totalValue | currencyInr }}</strong>
                      </td>
                    </tr>
                  } @empty {
                    <tr>
                      <td colspan="3" class="text-center text-muted" style="padding: 16px;">
                        No wastage reasons recorded.
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          </div>
        </div>
      }

      <!-- Staff Performance & Reconciliation -->
      @if (activeReportTab() === 'overview' || activeReportTab() === 'staff') {
        <div class="panel-box">
          <div class="panel-header">
            <div>
              <h2 class="heading-card">Staff Performance &amp; Sales Reconciliation</h2>
              <p class="text-muted text-xs">
                Order volume, gross/net sales, discounts, and cancellations attributed by
                server/cashier for {{ dateRange().label }}.
              </p>
            </div>
            <button class="btn btn-secondary btn-sm" (click)="refreshStaffPerformance()">
              <i class="ph ph-arrows-clockwise"></i>
              <span>Sync Staff Metrics</span>
            </button>
          </div>

          <div class="table-responsive">
            <table class="report-table">
              <thead>
                <tr>
                  <th>Staff Member</th>
                  <th>Role</th>
                  <th class="text-right">Orders</th>
                  <th class="text-right">Cancelled</th>
                  <th class="text-right">Discounts</th>
                  <th class="text-right">Total Sales</th>
                  <th class="text-right">Avg Bill</th>
                  <th class="text-right">Share %</th>
                </tr>
              </thead>
              <tbody>
                @for (st of staffReconciliation(); track st.staffId) {
                  <tr>
                    <td>
                      <strong>{{ st.name }}</strong>
                    </td>
                    <td>
                      <span class="tag-category">{{ st.role }}</span>
                    </td>
                    <td class="text-right">{{ st.ordersCount }}</td>
                    <td class="text-right" [class.text-crimson]="st.cancelledCount > 0">
                      {{ st.cancelledCount }}
                    </td>
                    <td class="text-right text-crimson">-{{ st.discounts | currencyInr }}</td>
                    <td class="text-right">
                      <strong>{{ st.totalSales | currencyInr }}</strong>
                    </td>
                    <td class="text-right">{{ st.averageOrderValue | currencyInr }}</td>
                    <td class="text-right font-mono">{{ st.sharePct }}%</td>
                  </tr>
                } @empty {
                  <tr>
                    <td colspan="8" class="text-center text-muted" style="padding: 20px;">
                      No staff-attributed orders recorded in this period.
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </div>
      }

      <!-- Daily Closing Report View -->
      @if (activeReportTab() === 'closing') {
        <div class="panel-box daily-closing-sheet">
          <div class="panel-header">
            <div>
              <h2 class="heading-card">Daily Closing &amp; End-of-Day Reconciliation</h2>
              <p class="text-muted text-xs">
                Authoritative daily till reconciliation: Gross Sales, Discounts, Taxes, Payments,
                Refunds (Payments − Refunds), COGS, Wastage &amp; Staff summary.
              </p>
            </div>
            <div class="closing-controls">
              <div
                class="date-input-wrap"
                style="flex-direction: row; align-items: center; gap: 8px;"
              >
                <label for="closingDateInput" style="margin: 0;">Business Date:</label>
                <input
                  id="closingDateInput"
                  type="date"
                  [ngModel]="closingDate()"
                  (ngModelChange)="closingDate.set($event); loadDailyClosingReport()"
                />
              </div>
              <button class="btn btn-secondary btn-sm" (click)="loadDailyClosingReport()">
                <i class="ph ph-arrows-clockwise"></i>
                <span>{{ isClosingLoading() ? 'Loading...' : 'Refresh' }}</span>
              </button>
              <button class="btn btn-secondary btn-sm" (click)="exportReport()">
                <i class="ph ph-file-csv"></i>
                <span>Export CSV</span>
              </button>
              <button class="btn btn-primary btn-sm" (click)="printReport()">
                <i class="ph ph-printer"></i>
                <span>Print Closing</span>
              </button>
            </div>
          </div>

          @let closing = effectiveDailyClosing();
          <div class="closing-grid">
            <div class="closing-card">
              <h3 class="sub-heading">1. Sales &amp; Tax Reconciliation</h3>
              <div class="closing-row">
                <span>Gross Sales (Subtotal)</span
                ><strong>{{ closing.grossSales | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Discounts &amp; Coupons</span
                ><strong class="text-crimson">-{{ closing.totalDiscounts | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Total GST (CGST + SGST)</span
                ><strong>{{ closing.totalTax | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Service Charge / Round-off</span
                ><strong>{{ closing.serviceChargeAndRoundOff | currencyInr }}</strong>
              </div>
              <div class="closing-row closing-total">
                <span>Net Billed Sales ({{ closing.orderCount }} orders)</span
                ><strong>{{ closing.netSales | currencyInr }}</strong>
              </div>
            </div>

            <div class="closing-card">
              <h3 class="sub-heading">2. Collections &amp; Refunds</h3>
              <div class="closing-row">
                <span>Cash Collected</span
                ><strong>{{ closing.cashCollections | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>UPI / QR Collected</span
                ><strong>{{ closing.upiCollections | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Card / Other Collected</span
                ><strong>{{ closing.otherCollections | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Total Payments Collected</span
                ><strong>{{ closing.totalCollections | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Completed Refunds ({{ closing.completedRefundCount }})</span
                ><strong class="text-crimson">-{{ closing.totalRefunds | currencyInr }}</strong>
              </div>
              <div class="closing-row closing-total">
                <span>Net Collections (Payments − Refunds)</span>
                <strong
                  [class.text-success]="closing.netCollections >= 0"
                  [class.text-crimson]="closing.netCollections < 0"
                >
                  {{ closing.netCollections | currencyInr }}
                </strong>
              </div>
            </div>

            <div class="closing-card">
              <h3 class="sub-heading">3. Receivables, COGS &amp; Wastage</h3>
              <div class="closing-row">
                <span>Outstanding Receivables</span
                ><strong>{{ closing.outstandingReceivables | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Food Cost (COGS)</span><strong>{{ closing.cogs | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Gross Profit</span
                ><strong class="text-success">{{ closing.grossProfit | currencyInr }}</strong>
              </div>
              <div class="closing-row">
                <span>Gross Margin</span><strong>{{ closing.grossMarginPct }}%</strong>
              </div>
              <div class="closing-row closing-total">
                <span>Recorded Wastage Loss</span
                ><strong class="text-crimson">{{ closing.wastageCost | currencyInr }}</strong>
              </div>
            </div>
          </div>

          <div class="sub-table-wrap" style="margin-top: 16px;">
            <h3 class="sub-heading">4. Staff Reconciliation ({{ closingDate() }})</h3>
            <table class="report-table">
              <thead>
                <tr>
                  <th>Staff Member</th>
                  <th>Role</th>
                  <th class="text-right">Orders</th>
                  <th class="text-right">Cancelled</th>
                  <th class="text-right">Total Sales</th>
                  <th class="text-right">Avg Bill</th>
                </tr>
              </thead>
              <tbody>
                @for (st of closing.staffPerformance; track st.staffId) {
                  <tr>
                    <td>
                      <strong>{{ st.name }}</strong>
                    </td>
                    <td>
                      <span class="tag-category">{{ st.role }}</span>
                    </td>
                    <td class="text-right">{{ st.ordersCount }}</td>
                    <td class="text-right">{{ st.cancelledCount }}</td>
                    <td class="text-right">
                      <strong>{{ st.totalSales | currencyInr }}</strong>
                    </td>
                    <td class="text-right">{{ st.averageOrderValue | currencyInr }}</td>
                  </tr>
                } @empty {
                  <tr>
                    <td colspan="6" class="text-center text-muted" style="padding: 16px;">
                      No staff orders recorded for {{ closingDate() }}.
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </div>
      }

      <!-- Expenses Tab -->
      @if (activeReportTab() === 'expenses') {
        <div class="metrics-section">
          <div class="metrics-section-title" style="justify-content: space-between;">
            <span style="display: flex; align-items: center; gap: 8px;">
              <i class="ph ph-wallet"></i>
              <span>Operating Expenses ({{ totalExpensesRupees() | currencyInr }})</span>
            </span>
            <button class="btn btn-secondary btn-sm" (click)="loadExpenses()">
              <i class="ph ph-arrows-clockwise"></i> Refresh
            </button>
          </div>

          <div class="table-card" style="padding: 16px; margin-bottom: 16px;">
            <h4 style="margin: 0 0 12px 0;">Record New Expense</h4>
            <div
              class="form-row"
              style="display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 10px;"
            >
              <select class="form-select" [(ngModel)]="expenseForm.category">
                <option value="RENT">Rent</option>
                <option value="UTILITIES">Utilities</option>
                <option value="SALARIES">Salaries</option>
                <option value="SUPPLIES">Supplies</option>
                <option value="MAINTENANCE">Maintenance</option>
                <option value="MARKETING">Marketing</option>
                <option value="MISC">Misc</option>
              </select>
              <input
                type="text"
                class="form-input"
                placeholder="Description *"
                [(ngModel)]="expenseForm.description"
              />
              <input
                type="number"
                min="0.01"
                step="0.01"
                class="form-input"
                placeholder="Amount (₹) *"
                [(ngModel)]="expenseForm.amountRupees"
              />
              <select class="form-select" [(ngModel)]="expenseForm.payment_method">
                <option value="CASH">Cash</option>
                <option value="UPI">UPI</option>
                <option value="CARD">Card</option>
                <option value="BANK_TRANSFER">Bank Transfer</option>
              </select>
              <input type="date" class="form-input" [(ngModel)]="expenseForm.expense_date" />
              <input
                type="text"
                class="form-input"
                placeholder="Vendor (optional)"
                [(ngModel)]="expenseForm.vendor_name"
              />
              <button class="btn btn-primary" [disabled]="isOpsBusy()" (click)="createExpense()">
                <i class="ph ph-plus"></i> Add Expense
              </button>
            </div>
          </div>

          <div class="table-card">
            <table class="data-table">
              <thead>
                <tr>
                  <th>Date</th>
                  <th>Category</th>
                  <th>Description</th>
                  <th>Vendor / Ref</th>
                  <th>Method</th>
                  <th class="text-right">Amount</th>
                  <th class="text-right">Action</th>
                </tr>
              </thead>
              <tbody>
                @for (exp of expenses(); track exp.id) {
                  <tr>
                    <td>{{ exp.expense_date }}</td>
                    <td>
                      <strong>{{ exp.category }}</strong>
                    </td>
                    <td>{{ exp.description }}</td>
                    <td class="text-muted text-xs">
                      {{ exp.vendor_name || '—' }}
                      @if (exp.reference_number) {
                        · {{ exp.reference_number }}
                      }
                    </td>
                    <td>{{ exp.payment_method }}</td>
                    <td class="text-right">
                      <strong>{{ exp.amount_paise / 100 | currencyInr }}</strong>
                    </td>
                    <td class="text-right">
                      <button
                        class="btn btn-secondary btn-xs"
                        [disabled]="isOpsBusy()"
                        (click)="deleteExpense(exp.id)"
                        title="Delete expense"
                      >
                        <i class="ph ph-trash"></i>
                      </button>
                    </td>
                  </tr>
                } @empty {
                  <tr>
                    <td colspan="7" class="text-center text-muted" style="padding: 24px;">
                      No expenses recorded for this period.
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </div>
      }

      <!-- Cash Drawer Tab -->
      @if (activeReportTab() === 'cash_drawer') {
        <div class="metrics-section">
          <div class="metrics-section-title" style="justify-content: space-between;">
            <span style="display: flex; align-items: center; gap: 8px;">
              <i class="ph ph-cash-register"></i>
              <span>Cash Drawer &amp; Shift Reconciliation</span>
            </span>
            <button class="btn btn-secondary btn-sm" (click)="loadCashDrawer()">
              <i class="ph ph-arrows-clockwise"></i> Refresh
            </button>
          </div>

          @if (!currentDrawer()) {
            <div class="table-card" style="padding: 20px; margin-bottom: 16px;">
              <h4 style="margin: 0 0 8px 0;">No Open Cash Shift</h4>
              <p class="text-muted text-xs" style="margin: 0 0 12px 0;">
                Open a cash drawer shift with the starting float to track cash sales, petty cash,
                and closing discrepancy.
              </p>
              <div style="display: flex; gap: 10px; flex-wrap: wrap; align-items: center;">
                <input
                  type="number"
                  min="0"
                  step="0.01"
                  class="form-input"
                  style="width: 180px;"
                  placeholder="Opening Float (₹)"
                  [(ngModel)]="openDrawerForm.openingFloatRupees"
                />
                <input
                  type="text"
                  class="form-input"
                  style="flex: 1; min-width: 200px;"
                  placeholder="Shift notes (optional)"
                  [(ngModel)]="openDrawerForm.notes"
                />
                <button class="btn btn-primary" [disabled]="isOpsBusy()" (click)="openCashShift()">
                  <i class="ph ph-lock-open"></i> Open Cash Shift
                </button>
              </div>
            </div>
          } @else {
            @let drawer = currentDrawer()!;
            <div class="kpi-grid" style="margin-bottom: 16px;">
              <div class="kpi-card">
                <span class="kpi-title">Opening Float</span>
                <strong class="kpi-value">{{
                  drawer.opening_float_paise / 100 | currencyInr
                }}</strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">Cash Sales</span>
                <strong class="kpi-value">{{ drawer.cash_sales_paise / 100 | currencyInr }}</strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">Cash In / Out</span>
                <strong class="kpi-value">
                  +{{ drawer.cash_in_paise / 100 | currencyInr }} / -{{
                    drawer.cash_out_paise / 100 | currencyInr
                  }}
                </strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">Expected Closing</span>
                <strong class="kpi-value">{{
                  drawer.expected_closing_paise / 100 | currencyInr
                }}</strong>
              </div>
            </div>

            <div
              style="display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 16px; margin-bottom: 16px;"
            >
              <div class="table-card" style="padding: 16px;">
                <h4 style="margin: 0 0 10px 0;">Record Cash Movement</h4>
                <div style="display: flex; flex-direction: column; gap: 10px;">
                  <select class="form-select" [(ngModel)]="movementForm.movement_type">
                    <option value="CASH_IN">Cash In</option>
                    <option value="CASH_OUT">Cash Out</option>
                    <option value="PETTY_CASH">Petty Cash</option>
                    <option value="SAFE_DROP">Safe Drop</option>
                  </select>
                  <input
                    type="number"
                    min="0.01"
                    step="0.01"
                    class="form-input"
                    placeholder="Amount (₹)"
                    [(ngModel)]="movementForm.amountRupees"
                  />
                  <input
                    type="text"
                    class="form-input"
                    placeholder="Reason *"
                    [(ngModel)]="movementForm.reason"
                  />
                  <button
                    class="btn btn-secondary"
                    [disabled]="isOpsBusy()"
                    (click)="recordCashMovement()"
                  >
                    Record Movement
                  </button>
                </div>
              </div>

              <div class="table-card" style="padding: 16px;">
                <h4 style="margin: 0 0 10px 0;">Close Cash Shift</h4>
                <div style="display: flex; flex-direction: column; gap: 10px;">
                  <input
                    type="number"
                    min="0"
                    step="0.01"
                    class="form-input"
                    placeholder="Actual Counted Cash (₹)"
                    [(ngModel)]="closeDrawerForm.actualClosingRupees"
                  />
                  <div class="text-xs text-muted">
                    Discrepancy preview:
                    <strong
                      [style.color]="closeDrawerDiscrepancyRupees() === 0 ? '#16a34a' : '#dc2626'"
                    >
                      {{ closeDrawerDiscrepancyRupees() | currencyInr }}
                    </strong>
                  </div>
                  <input
                    type="text"
                    class="form-input"
                    placeholder="Closing notes (optional)"
                    [(ngModel)]="closeDrawerForm.notes"
                  />
                  <button
                    class="btn btn-primary"
                    [disabled]="isOpsBusy()"
                    (click)="closeCashShift()"
                  >
                    <i class="ph ph-lock"></i> Close Shift
                  </button>
                </div>
              </div>
            </div>

            @if (drawer.movements && drawer.movements.length > 0) {
              <div class="table-card" style="margin-bottom: 16px;">
                <table class="data-table">
                  <thead>
                    <tr>
                      <th>Time</th>
                      <th>Type</th>
                      <th>Reason</th>
                      <th class="text-right">Amount</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (m of drawer.movements; track m.id) {
                      <tr>
                        <td class="text-xs text-muted">{{ m.created_at | date: 'short' }}</td>
                        <td>
                          <strong>{{ m.movement_type }}</strong>
                        </td>
                        <td>{{ m.reason }}</td>
                        <td class="text-right">{{ m.amount_paise / 100 | currencyInr }}</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
            }
          }

          <div class="table-card">
            <table class="data-table">
              <thead>
                <tr>
                  <th>Opened</th>
                  <th>Closed</th>
                  <th>Status</th>
                  <th class="text-right">Opening</th>
                  <th class="text-right">Expected</th>
                  <th class="text-right">Actual</th>
                  <th class="text-right">Discrepancy</th>
                </tr>
              </thead>
              <tbody>
                @for (s of cashDrawerHistory(); track s.id) {
                  <tr>
                    <td class="text-xs">{{ s.opened_at | date: 'short' }}</td>
                    <td class="text-xs">{{ s.closed_at ? (s.closed_at | date: 'short') : '—' }}</td>
                    <td>
                      <strong>{{ s.status }}</strong>
                    </td>
                    <td class="text-right">{{ s.opening_float_paise / 100 | currencyInr }}</td>
                    <td class="text-right">{{ s.expected_closing_paise / 100 | currencyInr }}</td>
                    <td class="text-right">
                      {{
                        s.actual_closing_paise != null
                          ? (s.actual_closing_paise / 100 | currencyInr)
                          : '—'
                      }}
                    </td>
                    <td class="text-right">
                      @if (s.discrepancy_paise != null) {
                        <strong [style.color]="s.discrepancy_paise === 0 ? '#16a34a' : '#dc2626'">
                          {{ s.discrepancy_paise / 100 | currencyInr }}
                        </strong>
                      } @else {
                        —
                      }
                    </td>
                  </tr>
                } @empty {
                  <tr>
                    <td colspan="7" class="text-center text-muted" style="padding: 20px;">
                      No cash drawer history yet.
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </div>
      }

      <!-- P&L Accounting Tab -->
      @if (activeReportTab() === 'pnl') {
        <div class="metrics-section">
          <div class="metrics-section-title" style="justify-content: space-between;">
            <span style="display: flex; align-items: center; gap: 8px;">
              <i class="ph ph-scales"></i>
              <span>Profit &amp; Loss (P&amp;L) Statement</span>
            </span>
            <button class="btn btn-secondary btn-sm" (click)="loadPnlReport()">
              <i class="ph ph-arrows-clockwise"></i> Refresh P&amp;L
            </button>
          </div>

          @if (pnlReport(); as pnl) {
            <div class="kpi-grid" style="margin-bottom: 16px;">
              <div class="kpi-card">
                <span class="kpi-title">Revenue</span>
                <strong class="kpi-value">{{ pnl.revenue_paise / 100 | currencyInr }}</strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">COGS + Wastage</span>
                <strong class="kpi-value">
                  {{ (pnl.cogs_paise + pnl.wastage_cost_paise) / 100 | currencyInr }}
                </strong>
                <span class="text-xs text-muted">
                  COGS: {{ pnl.cogs_paise / 100 | currencyInr }} · Waste:
                  {{ pnl.wastage_cost_paise / 100 | currencyInr }}
                </span>
              </div>
              <div class="kpi-card">
                <span class="kpi-title"
                  >Gross Profit ({{ pnl.gross_margin_percent | number: '1.1-1' }}%)</span
                >
                <strong class="kpi-value" style="color: #16a34a;">
                  {{ pnl.gross_profit_paise / 100 | currencyInr }}
                </strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">Operating Expenses</span>
                <strong class="kpi-value">{{
                  pnl.operating_expenses_paise / 100 | currencyInr
                }}</strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title">Payroll Paid</span>
                <strong class="kpi-value">{{ pnl.payroll_paid_paise / 100 | currencyInr }}</strong>
              </div>
              <div class="kpi-card">
                <span class="kpi-title"
                  >Net Profit ({{ pnl.net_margin_percent | number: '1.1-1' }}%)</span
                >
                <strong
                  class="kpi-value"
                  [style.color]="pnl.net_profit_paise >= 0 ? '#16a34a' : '#dc2626'"
                >
                  {{ pnl.net_profit_paise / 100 | currencyInr }}
                </strong>
              </div>
            </div>

            <div class="table-card">
              <table class="data-table">
                <thead>
                  <tr>
                    <th>Expense Category</th>
                    <th class="text-right">Amount</th>
                  </tr>
                </thead>
                <tbody>
                  @for (cat of pnl.expenses_by_category; track cat.category) {
                    <tr>
                      <td>
                        <strong>{{ cat.category }}</strong>
                      </td>
                      <td class="text-right">{{ cat.amount_paise / 100 | currencyInr }}</td>
                    </tr>
                  } @empty {
                    <tr>
                      <td colspan="2" class="text-center text-muted" style="padding: 16px;">
                        No operating expenses in this period.
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          } @else {
            <div class="table-card" style="padding: 24px; text-align: center;" class="text-muted">
              Loading P&amp;L report...
            </div>
          }
        </div>
      }

      <!-- Log Wastage Modal -->
      @if (showWastageModal()) {
        <div class="modal-overlay" (click)="onBackdropClick($event)">
          <div class="modal-card">
            <div class="modal-header">
              <div class="modal-title-wrap">
                <div class="badge-icon-crimson"><i class="ph ph-trash"></i></div>
                <div>
                  <h3 class="heading-card" style="margin: 0;">Record Inventory Wastage</h3>
                  <p class="text-muted text-xs" style="margin: 0;">
                    Deduct stock and record wastage reason
                  </p>
                </div>
              </div>
              <button class="close-btn" (click)="closeWastageModal()">
                <i class="ph ph-x"></i>
              </button>
            </div>

            <div class="modal-body">
              @if (wastageError()) {
                <div class="alert-banner alert-danger">
                  <i class="ph ph-warning-circle"></i>
                  <span>{{ wastageError() }}</span>
                </div>
              }

              <div class="form-group">
                <label class="form-label"
                  >Select Ingredient <span class="text-crimson">*</span></label
                >
                <select
                  class="form-select"
                  [ngModel]="selectedIngredientId()"
                  (ngModelChange)="onIngredientChange($event)"
                >
                  <option value="">-- Choose an Ingredient --</option>
                  @for (ing of activeIngredients(); track ing.id) {
                    <option [value]="ing.id">
                      {{ ing.name }} (Current: {{ ing.currentStock }} {{ ing.unit }})
                    </option>
                  }
                </select>
                @if (selectedIngredient()) {
                  <div class="available-stock-hint">
                    <span
                      >Available to waste:
                      <strong
                        >{{ availableStockForSelected() }} {{ selectedIngredient()?.unit }}</strong
                      ></span
                    >
                    <span class="text-muted text-xs"
                      >(Unreserved stock protecting active guest orders)</span
                    >
                  </div>
                }
              </div>

              <div class="form-row">
                <div class="form-group flex-1">
                  <label class="form-label"
                    >Wasted Quantity <span class="text-crimson">*</span></label
                  >
                  <input
                    type="number"
                    step="any"
                    min="0.01"
                    class="form-input"
                    [ngModel]="wastageQty()"
                    (ngModelChange)="wastageQty.set($event)"
                    placeholder="e.g. 1.5"
                  />
                </div>

                <div class="form-group flex-1">
                  <label class="form-label">Unit</label>
                  <input
                    type="text"
                    class="form-input"
                    [value]="selectedIngredient()?.unit || 'kg'"
                    readonly
                  />
                </div>
              </div>

              <div class="form-group">
                <label class="form-label">Wastage Reason <span class="text-crimson">*</span></label>
                <select
                  class="form-select"
                  [ngModel]="wastageReason()"
                  (ngModelChange)="wastageReason.set($event)"
                >
                  <option value="SPOILAGE">Spoilage / Rotting</option>
                  <option value="EXPIRY">Expired Shelf Life</option>
                  <option value="SPILLAGE">Kitchen Spillage / Breakage</option>
                  <option value="PREPARATION_WASTE">Preparation / Trimming Excess</option>
                  <option value="QUALITY_REJECTION">Quality / Texture Rejection</option>
                  <option value="OTHER">Other / Operational Waste</option>
                </select>
              </div>

              <div class="form-group">
                <label class="form-label">Notes & Incident Description</label>
                <textarea
                  class="form-textarea"
                  [ngModel]="wastageNotes()"
                  (ngModelChange)="wastageNotes.set($event)"
                  placeholder="Provide details for the wastage record..."
                ></textarea>
              </div>

              <div class="form-group">
                <label class="form-label">Recorded By Staff</label>
                <input
                  type="text"
                  class="form-input"
                  [ngModel]="wastageStaffName()"
                  (ngModelChange)="wastageStaffName.set($event)"
                  placeholder="Chef / Inventory Manager"
                />
              </div>
            </div>

            <div class="modal-footer">
              <button class="btn btn-secondary" (click)="closeWastageModal()">Cancel</button>
              <button
                class="btn btn-primary"
                (click)="submitWastage()"
                [disabled]="isSubmittingWastage()"
              >
                <i class="ph ph-check"></i>
                <span>{{
                  isSubmittingWastage() ? 'Recording...' : 'Confirm Wastage Deduction'
                }}</span>
              </button>
            </div>
          </div>
        </div>
      }
    </div>
  `,
  styles: [
    `
      .reports-page {
        display: flex;
        flex-direction: column;
        gap: 20px;
      }
      .page-header {
        display: flex;
        justify-content: space-between;
        align-items: flex-end;
        flex-wrap: wrap;
        gap: 16px;
      }
      .header-actions {
        display: flex;
        gap: 12px;
      }

      .filter-toolbar {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 16px;
        display: flex;
        flex-direction: column;
        gap: 12px;
      }

      .preset-group,
      .order-type-group {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 8px;
      }

      .filter-label {
        font-size: 0.8125rem;
        font-weight: 700;
        color: var(--color-text-secondary);
        display: flex;
        align-items: center;
        gap: 4px;
        margin-right: 6px;
      }

      .preset-btn {
        padding: 6px 12px;
        font-size: 0.8125rem;
        font-weight: 600;
        background: var(--color-bone-light);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-sm);
        color: var(--color-text-primary);
        cursor: pointer;
        transition: all var(--transition-fast);

        &:hover {
          background: var(--color-surface-hover);
          border-color: var(--color-taupe);
        }

        &.active {
          background: var(--color-onyx);
          color: #ffffff;
          border-color: var(--color-onyx);
        }
      }

      .custom-range-inputs {
        display: flex;
        gap: 16px;
        flex-wrap: wrap;
        padding-top: 8px;
        border-top: 1px dashed var(--color-border-subtle);
      }

      .date-input-wrap {
        display: flex;
        flex-direction: column;
        gap: 4px;

        label {
          font-size: 0.75rem;
          font-weight: 600;
          color: var(--color-text-muted);
        }

        input[type='date'] {
          padding: 6px 10px;
          font-size: 0.8125rem;
          border: 1px solid var(--color-border);
          border-radius: var(--radius-xs);
          background: var(--color-surface);
          color: var(--color-text-primary);
        }
      }

      .alert-banner {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 10px 14px;
        border-radius: var(--radius-sm);
        font-size: 0.875rem;

        &.alert-danger {
          background: var(--color-danger-bg);
          border: 1px solid var(--color-danger);
          color: var(--color-danger);
        }
      }

      .range-info-bar {
        display: flex;
        justify-content: space-between;
        align-items: center;
        padding: 10px 14px;
        background: var(--color-gold-subtle);
        border: 1px solid rgba(212, 175, 55, 0.3);
        border-radius: var(--radius-sm);
        font-size: 0.8125rem;
      }

      .range-summary-pill {
        font-weight: 600;
        color: var(--color-text-secondary);
      }

      .metrics-sections-container {
        display: flex;
        flex-direction: column;
        gap: 20px;
      }

      .metrics-section {
        display: flex;
        flex-direction: column;
        gap: 10px;
      }

      .metrics-section-title {
        font-size: 0.875rem;
        font-weight: 700;
        color: var(--color-text-secondary);
        display: flex;
        align-items: center;
        gap: 6px;

        i {
          font-size: 1.05rem;
          color: var(--color-crimson);
        }
      }

      .kpi-grid {
        display: grid;
        grid-template-columns: repeat(4, 1fr);
        gap: 14px;

        @media (max-width: 1200px) {
          grid-template-columns: repeat(3, 1fr);
        }
        @media (max-width: 800px) {
          grid-template-columns: repeat(2, 1fr);
        }
        @media (max-width: 500px) {
          grid-template-columns: 1fr;
        }

        &.grid-3-col {
          grid-template-columns: repeat(3, 1fr);
          @media (max-width: 800px) {
            grid-template-columns: 1fr;
          }
        }

        &.grid-2-col {
          grid-template-columns: repeat(2, 1fr);
          @media (max-width: 600px) {
            grid-template-columns: 1fr;
          }
        }
      }

      .kpi-card {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 18px;
        display: flex;
        flex-direction: column;
        gap: 4px;

        &.highlight-card {
          border-color: var(--color-success);
          background: var(--color-success-bg);
        }

        &.highlight-gold {
          border-color: var(--color-gold);
          background: var(--color-gold-subtle);
        }

        &.highlight-crimson {
          border-color: var(--color-crimson);
          background: var(--color-crimson-subtle);
        }
      }

      .kpi-title {
        font-size: 0.75rem;
        font-weight: 700;
        color: var(--color-text-muted);
        text-transform: uppercase;
        letter-spacing: 0.05em;
      }
      .kpi-val {
        font-size: 1.5rem;
        font-weight: 800;
        font-variant-numeric: tabular-nums;
      }
      .kpi-sub {
        font-size: 0.75rem;
        color: var(--color-text-muted);
      }
      .text-success {
        color: var(--color-success);
      }
      .text-crimson {
        color: var(--color-crimson);
      }
      .text-onyx {
        color: var(--color-onyx);
      }
      .font-bold {
        font-weight: 700;
      }
      .font-extrabold {
        font-weight: 800;
      }

      .empty-state-box {
        background: var(--color-surface);
        border: 1px dashed var(--color-border);
        border-radius: var(--radius-md);
        padding: 40px 20px;
        text-align: center;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 12px;

        .empty-icon {
          font-size: 2.5rem;
          color: var(--color-text-muted);
        }
      }

      .panel-box {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 22px;
        display: flex;
        flex-direction: column;
        gap: 18px;
      }

      .panel-header {
        display: flex;
        justify-content: space-between;
        align-items: flex-start;
        flex-wrap: wrap;
        gap: 12px;
      }

      .cogs-quick-stats {
        display: flex;
        gap: 12px;
        flex-wrap: wrap;
      }

      .stat-pill {
        font-size: 0.8125rem;
        background: var(--color-bone-light, #f9fafb);
        border: 1px solid var(--color-border, #e5e7eb);
        padding: 4px 10px;
        border-radius: 6px;
      }

      .order-types-grid {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 16px;
        @media (max-width: 600px) {
          grid-template-columns: 1fr;
        }
      }

      .order-type-card {
        border: 1px solid var(--color-border, #e5e7eb);
        border-radius: var(--radius-sm, 6px);
        padding: 16px;
        display: flex;
        flex-direction: column;
        gap: 10px;
        background: var(--color-bone-light, #f9fafb);

        .ot-head {
          display: flex;
          justify-content: space-between;
          align-items: center;
        }

        .ot-count {
          font-weight: 700;
          font-size: 0.875rem;
        }

        .ot-metric {
          display: flex;
          justify-content: space-between;
          align-items: center;
          font-size: 0.8125rem;
        }

        .ot-value {
          font-size: 1.125rem;
          font-weight: 800;
          color: var(--color-success);
        }

        .ot-sub {
          font-weight: 600;
          color: var(--color-text-primary);
        }
      }

      .badge-mode {
        font-size: 0.6875rem;
        font-weight: 800;
        letter-spacing: 0.05em;
        padding: 2px 6px;
        border-radius: var(--radius-xs);
        background: var(--color-bone-light);
        color: var(--color-text-secondary);
        border: 1px solid var(--color-border);
      }

      .badge-warning {
        background: var(--color-warning-bg);
        color: var(--color-warning);
        border: 1px solid rgba(212, 175, 55, 0.3);
        padding: 2px 8px;
        border-radius: var(--radius-xs);
        font-weight: 600;
        display: inline-flex;
        align-items: center;
        gap: 4px;
      }

      .table-responsive {
        overflow-x: auto;
      }

      .report-table {
        width: 100%;
        border-collapse: separate;
        border-spacing: 0;
        font-size: 0.8125rem;

        th,
        td {
          padding: 10px 12px;
          text-align: left;
          border-bottom: 1px solid var(--color-border-subtle);
        }

        th {
          font-weight: 700;
          color: var(--color-text-secondary);
          background: var(--color-bone-light);
        }

        .text-right {
          text-align: right;
        }
      }

      .tag-category {
        font-size: 0.75rem;
        padding: 2px 6px;
        background: var(--color-bone-light);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-xs);
        color: var(--color-text-secondary);
      }

      .badge-status-verified {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        color: var(--color-success);
        font-size: 0.75rem;
        font-weight: 600;
      }

      .badge-status-estimated {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        color: var(--color-warning);
        font-size: 0.75rem;
        font-weight: 600;
      }

      .wastage-summary-row {
        display: flex;
        gap: 20px;
        padding: 12px 16px;
        background: var(--color-crimson-subtle);
        border: 1px solid rgba(194, 24, 7, 0.2);
        border-radius: var(--radius-sm);
      }

      .wastage-kpi {
        display: flex;
        flex-direction: column;
        gap: 2px;
        .wk-label {
          font-size: 0.75rem;
          color: var(--color-crimson);
          font-weight: 700;
          text-transform: uppercase;
        }
        .wk-val {
          font-size: 1.25rem;
          font-weight: 800;
        }
      }

      .wastage-tables-grid {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 20px;
        @media (max-width: 800px) {
          grid-template-columns: 1fr;
        }
      }

      .sub-table-wrap {
        display: flex;
        flex-direction: column;
        gap: 8px;
      }

      .sub-heading {
        font-size: 0.875rem;
        font-weight: 700;
        margin: 0;
      }

      .reports-grid {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 24px;
        @media (max-width: 900px) {
          grid-template-columns: 1fr;
        }
      }

      .cat-progress-list {
        display: flex;
        flex-direction: column;
        gap: 16px;
      }
      .cat-bar-item {
        display: flex;
        flex-direction: column;
        gap: 6px;
      }
      .cat-info {
        display: flex;
        justify-content: space-between;
        font-size: 0.8125rem;
      }

      .bar-track {
        height: 8px;
        background: var(--color-bone-dark);
        border-radius: var(--radius-full);
        overflow: hidden;
      }

      .bar-fill {
        height: 100%;
        border-radius: var(--radius-full);
        &.crimson {
          background: var(--color-crimson);
        }
        &.dark {
          background: var(--color-onyx);
        }
        &.gold {
          background: var(--color-gold);
        }
        &.taupe {
          background: var(--color-taupe);
        }
      }

      .payment-modes-list {
        display: flex;
        flex-direction: column;
        gap: 14px;
      }
      .mode-item {
        display: flex;
        justify-content: space-between;
        align-items: center;
        padding: 12px 14px;
        background: var(--color-bone-light);
        border-radius: var(--radius-sm);
        border: 1px solid var(--color-border-subtle);
      }

      .mode-left {
        display: flex;
        align-items: center;
        gap: 12px;
      }
      .mode-icon {
        font-size: 1.5rem;
        color: var(--color-onyx);
      }
      .mode-right {
        text-align: right;
      }
      .pct {
        font-size: 1.125rem;
        font-weight: 800;
        display: block;
      }
      /* Tabs Navigation Bar */
      .tabs-nav-bar {
        display: inline-flex;
        gap: 6px;
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 5px;
        box-shadow: var(--shadow-xs);
        overflow-x: auto;
        max-width: 100%;
        margin-bottom: 4px;
      }

      .tab-btn {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        padding: 9px 16px;
        background: transparent;
        border: 1px solid transparent;
        border-radius: var(--radius-sm);
        font-weight: 600;
        font-size: 0.875rem;
        color: var(--color-text-secondary);
        cursor: pointer;
        white-space: nowrap;
        transition: all var(--transition-fast);
        user-select: none;

        .tab-icon {
          font-size: 1.15rem;
          color: var(--color-taupe);
          transition: all var(--transition-fast);
        }

        .tab-title {
          font-weight: 600;
        }

        .tab-count-pill {
          font-size: 0.6875rem;
          font-weight: 700;
          padding: 2px 7px;
          border-radius: var(--radius-full);
          background: var(--color-bone-light);
          color: var(--color-text-muted);
          border: 1px solid var(--color-border-subtle);
          transition: all var(--transition-fast);
        }

        &:hover:not(.active) {
          background: var(--color-bone-light);
          color: var(--color-onyx);

          .tab-icon {
            color: var(--color-onyx);
          }
        }

        &.active {
          background: var(--color-onyx);
          color: #ffffff;
          border-color: var(--color-onyx);
          box-shadow: 0 4px 12px rgba(18, 18, 18, 0.2);

          .tab-icon {
            color: var(--color-gold);
          }

          .tab-count-pill {
            background: rgba(255, 255, 255, 0.2);
            color: #ffffff;
            border-color: transparent;
          }
        }
      }

      /* Double Grid for Visual Canvases */
      .charts-double-grid {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 20px;

        @media (max-width: 900px) {
          grid-template-columns: 1fr;
        }
      }

      .chart-canvas-panel {
        display: flex;
        flex-direction: column;
        gap: 16px;
      }

      .chart-summary-stat {
        .stat-badge-rev {
          font-size: 0.875rem;
          font-weight: 700;
          color: var(--color-crimson);
          background: var(--color-crimson-subtle);
          padding: 4px 10px;
          border-radius: var(--radius-full);
          display: inline-flex;
          align-items: center;
          gap: 4px;
        }
      }

      .svg-trend-canvas-wrap {
        width: 100%;
        background: var(--color-bone-light);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-sm);
        padding: 10px 6px;
        overflow: hidden;
      }

      .trend-canvas-svg {
        width: 100%;
        height: auto;
        min-height: 180px;
        max-height: 240px;
        display: block;
      }

      /* Flow Bar Chart */
      .financial-bars-flow {
        display: flex;
        flex-direction: column;
        gap: 14px;
        justify-content: center;
        height: 100%;
      }

      .flow-bar-row {
        display: flex;
        flex-direction: column;
        gap: 4px;
      }

      .flow-bar-head {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
      }

      .flow-label {
        font-size: 0.8125rem;
        font-weight: 700;
        color: var(--color-text-secondary);
      }

      .flow-val-group {
        display: flex;
        align-items: baseline;
        gap: 6px;
      }

      .flow-val {
        font-size: 0.875rem;
        font-weight: 800;
        color: var(--color-onyx);
      }

      .flow-pct {
        font-size: 0.75rem;
        font-weight: 600;
        color: var(--color-text-muted);
      }

      .flow-bar-track {
        height: 8px;
        background: var(--color-bone-light);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-full);
        overflow: hidden;
      }

      .flow-bar-fill {
        height: 100%;
        border-radius: var(--radius-full);
        transition: width var(--transition-normal);
      }

      .flow-bar-sub {
        font-size: 0.6875rem;
        color: var(--color-text-muted);
      }

      /* Wastage Infographic */
      .wastage-infographic-grid {
        display: grid;
        grid-template-columns: 1.2fr 0.8fr;
        gap: 20px;
        background: var(--color-bone-light);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-sm);
        padding: 16px;

        @media (max-width: 800px) {
          grid-template-columns: 1fr;
        }
      }

      .donut-wrap {
        display: flex;
        align-items: center;
        gap: 20px;
        flex-wrap: wrap;
      }

      .donut-svg {
        width: 140px;
        height: 140px;
        flex-shrink: 0;
      }

      .donut-legend {
        display: flex;
        flex-direction: column;
        gap: 8px;
        flex: 1;
        min-width: 180px;
      }

      .d-leg-item {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: 0.75rem;
      }

      .d-dot {
        width: 10px;
        height: 10px;
        border-radius: 50%;
        flex-shrink: 0;
      }

      .d-label {
        color: var(--color-text-secondary);
        flex: 1;
      }

      .d-val {
        color: var(--color-onyx);
        font-weight: 700;
      }

      .wastage-summary-cards {
        display: flex;
        flex-direction: column;
        gap: 10px;
        justify-content: center;
      }

      .amt {
        font-size: 0.75rem;
        color: var(--color-text-muted);
      }

      /* Modal Styles */
      .modal-overlay {
        position: fixed;
        top: 0;
        left: 0;
        right: 0;
        bottom: 0;
        background: rgba(18, 18, 18, 0.5);
        backdrop-filter: blur(4px);
        z-index: 1000;
        display: flex;
        align-items: center;
        justify-content: center;
        padding: 16px;
      }

      .modal-card {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        max-width: 500px;
        width: 100%;
        box-shadow: var(--shadow-lg);
        overflow: hidden;
      }

      .modal-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
        padding: 16px 20px;
        border-bottom: 1px solid var(--color-border);
      }

      .modal-title-wrap {
        display: flex;
        align-items: center;
        gap: 12px;
      }

      .badge-icon-crimson {
        width: 36px;
        height: 36px;
        border-radius: 50%;
        background: var(--color-crimson-subtle);
        color: var(--color-crimson);
        display: flex;
        align-items: center;
        justify-content: center;
        font-size: 1.25rem;
      }

      .close-btn {
        background: transparent;
        border: none;
        font-size: 1.25rem;
        color: var(--color-text-muted);
        cursor: pointer;
        &:hover {
          color: var(--color-text-primary);
        }
      }

      .modal-body {
        padding: 20px;
        display: flex;
        flex-direction: column;
        gap: 14px;
      }

      .form-group {
        display: flex;
        flex-direction: column;
        gap: 6px;
      }

      .form-row {
        display: flex;
        gap: 12px;
      }

      .flex-1 {
        flex: 1;
      }

      .form-label {
        font-size: 0.8125rem;
        font-weight: 700;
        color: var(--color-text-primary);
      }

      .form-input,
      .form-select,
      .form-textarea {
        padding: 8px 12px;
        font-size: 0.875rem;
        border: 1px solid var(--color-border);
        border-radius: var(--radius-xs);
        outline: none;
        background: var(--color-surface);
        color: var(--color-text-primary);
        &:focus {
          border-color: var(--color-onyx);
        }
      }

      .form-textarea {
        resize: vertical;
        min-height: 60px;
      }

      .available-stock-hint {
        font-size: 0.75rem;
        color: var(--color-success);
        display: flex;
        align-items: center;
        gap: 6px;
      }

      .modal-footer {
        display: flex;
        justify-content: flex-end;
        gap: 10px;
        padding: 14px 20px;
        background: var(--color-bone-light);
        border-top: 1px solid var(--color-border);
      }

      @media print {
        .header-actions,
        .filter-toolbar,
        .tabs-nav-bar,
        .closing-controls,
        .modal-overlay,
        .btn {
          display: none !important;
        }
        .reports-page {
          gap: 10px;
        }
        .panel-box,
        .kpi-card {
          box-shadow: none !important;
          border-color: var(--color-border) !important;
          break-inside: avoid;
        }
      }

      .closing-controls {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 10px;
      }
      .closing-grid {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 16px;
        margin-top: 12px;

        @media (max-width: 1024px) {
          grid-template-columns: 1fr;
        }
      }
      .closing-card {
        background: var(--color-bone-light);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-sm);
        padding: 14px 16px;
        display: flex;
        flex-direction: column;
        gap: 8px;
      }
      .closing-row {
        display: flex;
        justify-content: space-between;
        align-items: center;
        font-size: 0.85rem;
        color: var(--color-text-secondary);
        padding: 4px 0;
        border-bottom: 1px dashed var(--color-border-subtle);

        &:last-child {
          border-bottom: none;
        }
        &.closing-total {
          padding-top: 8px;
          margin-top: 4px;
          border-top: 1px solid var(--color-border);
          border-bottom: none;
          font-size: 0.92rem;
          color: var(--color-text-primary);
          font-weight: 700;
        }
      }
    `,
  ],
})
export class ReportsComponent {
  private dataService = inject(RestaurantDataService);
  private api = inject(ApiClientService);
  private mock = this.dataService;
  private toastService = inject(ToastService);

  constructor() {
    this.dataService.loadInventory();
    this.dataService.loadCustomers();
  }

  readonly isOrdersLoading = computed(
    () => this.dataService.isOrdersLoading() || !this.dataService.ordersLoaded(),
  );
  readonly isInventoryLoading = computed(
    () => this.dataService.isInventoryLoading() || !this.dataService.inventoryLoaded(),
  );
  readonly isLoading = computed(() => this.isOrdersLoading() || this.isInventoryLoading());
  readonly isExporting = signal<boolean>(false);
  readonly closingDate = signal<string>(formatLocalDate(new Date()));
  readonly isClosingLoading = signal<boolean>(false);
  readonly backendDailyClosing = signal<any | null>(null);
  readonly backendStaffPerf = signal<any[] | null>(null);

  orders = this.mock.orders;
  categories = this.mock.categories;
  menuItems = this.mock.menuItems;
  restaurant = this.dataService.restaurant;

  // Tab View Navigation
  activeReportTab = signal<ReportViewTab>('overview');

  // Filter Signals
  selectedPreset = signal<DateRangePreset>('this_month');
  customStart = signal<string>('');
  customEnd = signal<string>('');
  orderTypeFilter = signal<'ALL' | 'DINE_IN' | 'TAKEAWAY'>('ALL');

  // Computed Date Range
  dateRange = computed(() => {
    return computeDateRange(this.selectedPreset(), this.customStart(), this.customEnd());
  });

  // Range & Type Filtered Orders
  filteredOrders = computed(() => {
    const dr = this.dateRange();
    const ot = this.orderTypeFilter();
    return this.orders().filter((o) => {
      const inDate = isTimestampInRange(o.createdAt, dr);
      const inType = ot === 'ALL' || o.orderType === ot;
      return inDate && inType;
    });
  });

  // Range Filtered Child Records
  rangeSplitBills = computed(() => {
    const ordIds = new Set(this.filteredOrders().map((o) => o.id));
    return this.mock.splitBills().filter((b) => ordIds.has(b.orderId));
  });

  rangeRefunds = computed(() => {
    const dr = this.dateRange();
    return this.mock.refunds().filter((r) => {
      const ts = getRefundCompletionTimestamp(r) || r.createdAt;
      return isTimestampInRange(ts, dr);
    });
  });

  rangeMovements = computed(() => {
    const dr = this.dateRange();
    return this.mock.stockMovements().filter((m) => isTimestampInRange(m.timestamp, dr));
  });

  // Applicable orders for financial reporting (respecting order type filter)
  applicableOrders = computed(() => {
    const ot = this.orderTypeFilter();
    return ot === 'ALL' ? this.orders() : this.orders().filter((o) => o.orderType === ot);
  });

  // Authoritative Financial Summary
  financialSummary = computed(() => {
    return calculateFinancialSummary(
      this.applicableOrders(),
      this.mock.splitBills(),
      this.mock.refunds(),
      this.dateRange(),
    );
  });

  grossSales = computed(() => this.financialSummary().grossSales);
  totalDiscounts = computed(() => this.financialSummary().totalDiscounts);
  netSales = computed(() => this.financialSummary().netSales);
  collectedRevenue = computed(() => this.financialSummary().collectedRevenue);
  totalRefunds = computed(() => this.financialSummary().totalRefunds);
  completedRefundsCount = computed(() => this.financialSummary().completedRefundsCount);
  netCollections = computed(() => this.financialSummary().netCollections);
  netRevenue = computed(() => this.financialSummary().netRevenue);
  outstandingReceivables = computed(() => this.financialSummary().outstandingReceivables);
  fulfilledOrdersCount = computed(() => this.financialSummary().fulfilledOrdersCount);
  totalTaxCollected = computed(() => this.financialSummary().netTax);
  paidOrdersCount = computed(() => this.financialSummary().paidOrdersCount);
  averageOrderValue = computed(() => this.financialSummary().averageOrderValue);
  hasEstimatedSettlements = computed(() => this.financialSummary().hasEstimatedSettlements);

  outstandingSplitBalance = computed(() => {
    const unpaidSplits = this.mock.splitBills().filter((b) => b.paymentStatus === 'UNPAID');
    return Math.round(unpaidSplits.reduce((acc, curr) => acc + curr.totalAmount, 0) * 100) / 100;
  });

  // Order Type Breakdown
  orderTypeBreakdown = computed(() => {
    return calculateOrderTypeBreakdown(
      this.orders(),
      this.mock.splitBills(),
      this.mock.refunds(),
      this.dateRange(),
    );
  });

  // Orders eligible for COGS: fulfilled in the active date window (attributed by fulfillment timestamp)
  cogsEligibleOrders = computed(() => {
    const dr = this.dateRange();
    const ot = this.orderTypeFilter();
    const allMovements = this.mock.stockMovements();
    return this.orders().filter((o) => {
      if (o.status !== 'DISPATCHED' && o.status !== 'SERVED' && o.status !== 'COMPLETED')
        return false;
      const inType = ot === 'ALL' || o.orderType === ot;
      if (!inType) return false;
      const fulfillmentTs = getOrderFulfillmentTimestamp(o, allMovements);
      return fulfillmentTs ? isTimestampInRange(fulfillmentTs, dr) : false;
    });
  });

  cogsSplitBills = computed(() => {
    const ordIds = new Set(this.cogsEligibleOrders().map((o) => o.id));
    return this.mock.splitBills().filter((b) => ordIds.has(b.orderId));
  });

  // COGS & Gross Profit Summary (uses authoritative fulfillment date attribution)
  cogsSummary = computed(() => {
    return calculateCogsSummary(
      this.cogsEligibleOrders(),
      this.mock.recipes(),
      this.mock.ingredients(),
      this.cogsSplitBills(),
      this.rangeRefunds(),
      this.mock.stockMovements(),
      this.dateRange(),
    );
  });

  // Wastage Summary
  wastageSummary = computed(() => {
    return calculateWastageSummary(this.rangeMovements(), this.mock.ingredients());
  });

  // Category Breakdown
  categoryBreakdown = computed(() => {
    const validOrders = this.filteredOrders().filter((o) => o.status !== 'CANCELLED');
    const catMap = new Map<string, { name: string; amount: number; quantity: number }>();

    for (const ord of validOrders) {
      for (const item of ord.items) {
        const menuItem = this.menuItems().find((m) => m.id === item.menuItemId);
        let categoryName = 'Other Dishes';
        let categoryId = 'other';

        if (menuItem) {
          const cat = this.categories().find((c) => c.id === menuItem.categoryId);
          if (cat) {
            categoryName = cat.name;
            categoryId = cat.id;
          }
        }

        const existing = catMap.get(categoryId) || { name: categoryName, amount: 0, quantity: 0 };
        existing.amount += item.itemTotal;
        existing.quantity += item.quantity;
        catMap.set(categoryId, existing);
      }
    }

    const totalSales = Array.from(catMap.values()).reduce((sum, c) => sum + c.amount, 0);
    const colorClasses = ['crimson', 'dark', 'gold', 'taupe'];

    return Array.from(catMap.values())
      .map((c, index) => ({
        name: c.name,
        amount: c.amount,
        quantity: c.quantity,
        percentage: totalSales > 0 ? Math.round((c.amount / totalSales) * 100) : 0,
        colorClass: colorClasses[index % colorClasses.length],
      }))
      .sort((a, b) => b.amount - a.amount);
  });

  // Payment Breakdown
  paymentBreakdown = computed(() => {
    const modeMap = new Map<
      string,
      { name: string; subtitle: string; icon: string; amount: number; count: number }
    >();

    for (const ord of this.filteredOrders()) {
      if (ord.isSplit) {
        const paidSplits = this.rangeSplitBills().filter(
          (b) =>
            b.orderId === ord.id && (b.paymentStatus === 'PAID' || b.paymentStatus === 'REFUNDED'),
        );
        for (const split of paidSplits) {
          const method = (split.paymentMethod || 'UPI').toUpperCase();
          const existing = modeMap.get(method) || this.getPaymentModeMeta(method);
          existing.amount += split.totalAmount;
          existing.count += 1;
          modeMap.set(method, existing);
        }
      } else if (ord.paymentStatus === 'PAID' || ord.paymentStatus === 'REFUNDED') {
        const method = (ord.paymentMethod || 'UPI').toUpperCase();
        const existing = modeMap.get(method) || this.getPaymentModeMeta(method);
        existing.amount += ord.totalAmount;
        existing.count += 1;
        modeMap.set(method, existing);
      }
    }

    const totalPaid = Array.from(modeMap.values()).reduce((sum, m) => sum + m.amount, 0);

    return Array.from(modeMap.values())
      .map((m) => ({
        ...m,
        percentage: totalPaid > 0 ? Math.round((m.amount / totalPaid) * 100) : 0,
      }))
      .sort((a, b) => b.amount - a.amount);
  });

  // Trend Chart Computations
  revenueTrendPoints = computed(() => {
    const orders = this.filteredOrders().filter((o) => o.status !== 'CANCELLED');
    const refunds = this.rangeRefunds();
    const range = this.dateRange();

    // Grouping strategy based on window size
    const daysDiff = Math.max(1, Math.round((range.endMs - range.startMs) / (1000 * 60 * 60 * 24)));

    if (daysDiff <= 2) {
      // Hourly bins (10:00 to 23:00)
      const hours = [10, 12, 14, 16, 18, 20, 22];
      const data = hours.map((h) => {
        const hOrders = orders.filter((o) => {
          const ordH = new Date(o.createdAt).getHours();
          return Math.abs(ordH - h) <= 1;
        });
        const rev = hOrders.reduce((sum, o) => sum + (o.totalAmount || 0), 0);
        const ref = refunds
          .filter((r) => {
            const refH = new Date(r.createdAt).getHours();
            return Math.abs(refH - h) <= 1;
          })
          .reduce((sum, r) => sum + (r.refundAmount || 0), 0);
        return {
          label: `${h}:00`,
          revenue: rev,
          refunds: ref,
        };
      });

      return this.formatTrendChart(data);
    }

    if (daysDiff <= 14) {
      // Daily breakdown
      const daysMap = new Map<string, { label: string; revenue: number; refunds: number }>();
      const cur = new Date(range.startMs);
      const end = new Date(range.endMs);

      while (cur <= end) {
        const key = cur.toISOString().slice(0, 10);
        const label = cur.toLocaleDateString('en-US', { weekday: 'short', day: 'numeric' });
        daysMap.set(key, { label, revenue: 0, refunds: 0 });
        cur.setDate(cur.getDate() + 1);
      }

      for (const ord of orders) {
        const key = new Date(ord.createdAt).toISOString().slice(0, 10);
        const entry = daysMap.get(key);
        if (entry) entry.revenue += ord.totalAmount || 0;
      }
      for (const ref of refunds) {
        const key = new Date(ref.createdAt).toISOString().slice(0, 10);
        const entry = daysMap.get(key);
        if (entry) entry.refunds += ref.refundAmount || 0;
      }

      return this.formatTrendChart(Array.from(daysMap.values()));
    }

    // Weekly or monthly aggregations (up to 7 intervals)
    const stepMs = (range.endMs - range.startMs) / 7;
    const intervals: { label: string; revenue: number; refunds: number }[] = [];

    for (let i = 0; i < 7; i++) {
      const bStart = range.startMs + i * stepMs;
      const bEnd = bStart + stepMs;
      const d = new Date(bStart);
      const label = d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
      const rev = orders
        .filter((o) => {
          const t = new Date(o.createdAt).getTime();
          return t >= bStart && t < bEnd;
        })
        .reduce((sum, o) => sum + (o.totalAmount || 0), 0);
      const ref = refunds
        .filter((r) => {
          const t = new Date(r.createdAt).getTime();
          return t >= bStart && t < bEnd;
        })
        .reduce((sum, r) => sum + (r.refundAmount || 0), 0);

      intervals.push({ label, revenue: rev, refunds: ref });
    }

    return this.formatTrendChart(intervals);
  });

  private formatTrendChart(items: { label: string; revenue: number; refunds: number }[]) {
    const width = 640;
    const height = 220;
    const padX = 50;
    const padY = 30;
    const chartW = width - padX * 2;
    const chartH = height - padY * 2;

    const maxVal = Math.max(...items.map((i) => i.revenue), 1000);
    const stepX = items.length > 1 ? chartW / (items.length - 1) : chartW / 2;

    const points = items.map((it, idx) => {
      const x = padX + idx * stepX;
      const y = padY + chartH - (it.revenue / maxVal) * chartH;
      return {
        ...it,
        x: Math.round(x),
        y: Math.round(y),
      };
    });

    const pathD =
      points.length > 0
        ? points.map((p, i) => `${i === 0 ? 'M' : 'L'} ${p.x} ${p.y}`).join(' ')
        : '';
    const areaD =
      points.length > 0
        ? `${pathD} L ${points[points.length - 1].x} ${padY + chartH} L ${points[0].x} ${padY + chartH} Z`
        : '';

    return {
      points,
      pathD,
      areaD,
      maxVal,
      gridLines: [
        { y: padY, val: maxVal },
        { y: padY + chartH / 2, val: Math.round(maxVal / 2) },
        { y: padY + chartH, val: 0 },
      ],
      baselineY: padY + chartH,
    };
  }

  // Cost vs Profit Distribution Bar Data
  costProfitComparison = computed(() => {
    const netRev = Math.max(0, this.netRevenue());
    const cogs = Math.max(0, this.cogsSummary().totalCogs);
    const profit = Math.max(0, this.cogsSummary().grossProfit);
    const tax = Math.max(0, this.totalTaxCollected());
    const waste = Math.max(0, this.wastageSummary().totalWastageValue);

    const max = Math.max(netRev, cogs + profit, 1000);
    const getPct = (val: number) => (val > 0 ? Math.min(100, Math.round((val / max) * 100)) : 0);

    return [
      {
        label: 'Net Collections',
        value: netRev,
        pct: getPct(netRev),
        color: 'var(--color-success)',
        sub: 'Collected revenue minus refunds',
      },
      {
        label: 'Recipe COGS',
        value: cogs,
        pct: getPct(cogs),
        color: 'var(--color-onyx)',
        sub: 'Food raw ingredients cost',
      },
      {
        label: 'Gross Profit',
        value: profit,
        pct: getPct(profit),
        color: 'var(--color-gold)',
        sub: 'Retained margin post-food cost',
      },
      {
        label: 'Total GST',
        value: tax,
        pct: getPct(tax),
        color: 'var(--color-taupe)',
        sub: 'Billed tax less proportional completed refund tax',
      },
      {
        label: 'Wastage Loss',
        value: waste,
        pct: getPct(waste),
        color: 'var(--color-crimson)',
        sub: 'Spoilage, expiration & kitchen waste',
      },
    ];
  });

  // Wastage Reason Chart Data
  wastageReasonChart = computed(() => {
    const summary = this.wastageSummary();
    const colors = [
      'var(--color-crimson)',
      'var(--color-gold)',
      'var(--color-onyx)',
      'var(--color-taupe)',
      '#a83232',
      '#786450',
    ];

    const totalVal = summary.totalWastageValue;
    return summary.byReason.map((r, i) => ({
      reason: r.reason,
      label: this.formatReasonLabel(r.reason),
      count: r.movementCount,
      value: r.totalValue,
      percentage: totalVal > 0 ? Math.round((r.totalValue / totalVal) * 100) : 0,
      color: colors[i % colors.length],
    }));
  });

  // Wastage Donut SVG Slices
  wastageDonutSlices = computed(() => {
    const data = this.wastageReasonChart();
    const total = data.reduce((acc, d) => acc + d.value, 0);
    if (total <= 0) return [];

    let currentAngle = 0;
    const radius = 60;
    const cx = 80;
    const cy = 80;

    return data.map((d) => {
      const sliceAngle = (d.value / total) * 360;
      const startAngle = currentAngle;
      const endAngle = currentAngle + sliceAngle;
      currentAngle += sliceAngle;

      const x1 = cx + radius * Math.cos((Math.PI * (startAngle - 90)) / 180);
      const y1 = cy + radius * Math.sin((Math.PI * (startAngle - 90)) / 180);
      const x2 = cx + radius * Math.cos((Math.PI * (endAngle - 90)) / 180);
      const y2 = cy + radius * Math.sin((Math.PI * (endAngle - 90)) / 180);

      const largeArc = sliceAngle > 180 ? 1 : 0;
      const pathD =
        sliceAngle >= 359.9
          ? `M ${cx} ${cy - radius} A ${radius} ${radius} 0 1 1 ${cx - 0.01} ${cy - radius} Z`
          : `M ${cx} ${cy} L ${x1} ${y1} A ${radius} ${radius} 0 ${largeArc} 1 ${x2} ${y2} Z`;

      return {
        ...d,
        pathD,
      };
    });
  });

  // Wastage Modal State
  showWastageModal = signal<boolean>(false);
  selectedIngredientId = signal<string>('');
  wastageQty = signal<number | null>(null);
  wastageReason = signal<WastageReasonType>('SPOILAGE');
  wastageNotes = signal<string>('');
  wastageStaffName = signal<string>('Kitchen Admin');
  wastageError = signal<string>('');
  isSubmittingWastage = signal<boolean>(false);

  activeIngredients = computed(() => {
    return this.mock.ingredients().filter((i) => i.isActive);
  });

  selectedIngredient = computed(() => {
    const id = this.selectedIngredientId();
    if (!id) return null;
    return this.activeIngredients().find((i) => i.id === id) || null;
  });

  availableStockForSelected = computed(() => {
    const ing = this.selectedIngredient();
    if (!ing) return 0;
    const activeRes = this.mock
      .stockReservations()
      .filter((r) => r.ingredientId === ing.id)
      .reduce((sum, r) => sum + r.quantity, 0);
    return Math.max(0, Math.round((ing.currentStock - activeRes) * 1000) / 1000);
  });

  setPreset(preset: DateRangePreset): void {
    this.selectedPreset.set(preset);
  }

  openWastageModal(): void {
    this.selectedIngredientId.set('');
    this.wastageQty.set(null);
    this.wastageReason.set('SPOILAGE');
    this.wastageNotes.set('');
    this.wastageStaffName.set('Kitchen Admin');
    this.wastageError.set('');
    this.isSubmittingWastage.set(false);
    this.showWastageModal.set(true);
  }

  closeWastageModal(): void {
    this.showWastageModal.set(false);
    this.wastageError.set('');
  }

  onIngredientChange(id: string): void {
    this.selectedIngredientId.set(id);
    this.wastageError.set('');
  }

  onBackdropClick(event: MouseEvent): void {
    if ((event.target as HTMLElement).classList.contains('modal-overlay')) {
      this.closeWastageModal();
    }
  }

  submitWastage(): void {
    const ing = this.selectedIngredient();
    if (!ing) {
      this.wastageError.set('Please select an ingredient.');
      return;
    }

    const qty = this.wastageQty();
    if (qty === null || isNaN(qty) || qty <= 0) {
      this.wastageError.set('Please specify a positive wastage quantity.');
      return;
    }

    const avail = this.availableStockForSelected();
    if (qty > avail) {
      this.wastageError.set(
        `Insufficient available unreserved stock. Current available is ${avail} ${ing.unit}.`,
      );
      return;
    }

    this.isSubmittingWastage.set(true);
    this.wastageError.set('');

    const note = this.wastageNotes().trim();
    const reasonText = note ? `${this.wastageReason()} - ${note}` : this.wastageReason();

    const res = this.mock.recordWastage({
      ingredientId: ing.id,
      quantity: qty,
      unit: ing.unit,
      reason: reasonText,
      staffName: this.wastageStaffName().trim() || 'Kitchen Admin',
      idempotencyKey: generateIdempotencyKey('wastage'),
    });

    this.isSubmittingWastage.set(false);

    if (!res.success) {
      this.wastageError.set(res.error || 'Failed to record wastage');
      return;
    }

    this.toastService.success(`Wastage logged: ${qty} ${ing.unit} of ${ing.name} deducted.`);
    this.closeWastageModal();
  }

  formatReasonLabel(reason: string): string {
    switch (reason) {
      case 'SPOILAGE':
        return 'Spoilage / Rotting';
      case 'EXPIRY':
        return 'Expired Shelf Life';
      case 'SPILLAGE':
        return 'Kitchen Spillage / Breakage';
      case 'PREPARATION_WASTE':
        return 'Preparation / Trimming Excess';
      case 'QUALITY_REJECTION':
        return 'Quality / Texture Rejection';
      case 'OTHER':
        return 'Other Operational Waste';
      default:
        return reason;
    }
  }

  private getPaymentModeMeta(method: string): {
    name: string;
    subtitle: string;
    icon: string;
    amount: number;
    count: number;
  } {
    let name = 'UPI / QR Scan';
    let subtitle = 'PhonePe, GPay, Paytm, BHIM';
    let icon = 'ph-qr-code';

    if (method === 'CASH') {
      name = 'Cash Settlement';
      subtitle = 'Physical currency tender';
      icon = 'ph-money';
    } else if (method === 'CARD') {
      name = 'Credit / Debit Card';
      subtitle = 'POS terminal swipe/tap';
      icon = 'ph-credit-card';
    }

    return { name, subtitle, icon, amount: 0, count: 0 };
  }

  staffReconciliation = computed(() => {
    const remote = this.backendStaffPerf();
    if (remote && remote.length > 0) {
      const total = remote.reduce((s, r) => s + (r.total_sales_paise || 0) / 100, 0);
      return remote.map((r) => {
        const sales = Math.round(((r.total_sales_paise || 0) / 100) * 100) / 100;
        return {
          staffId: r.staff_id || r.name,
          name: r.name || 'Staff',
          role: r.role || 'STAFF',
          ordersCount: Number(r.orders_count || 0),
          cancelledCount: Number(r.cancelled_orders_count || 0),
          discounts: 0,
          totalSales: sales,
          averageOrderValue: Math.round(((r.average_order_value_paise || 0) / 100) * 100) / 100,
          sharePct: total > 0 ? Math.round((sales / total) * 100) : 0,
        };
      });
    }

    const staffList = this.mock.staffMembers();
    const map = new Map<
      string,
      {
        staffId: string;
        name: string;
        role: string;
        ordersCount: number;
        cancelledCount: number;
        discounts: number;
        totalSales: number;
      }
    >();

    for (const ord of this.filteredOrders()) {
      const sid = ord.serverStaffId || 'unassigned';
      const member = staffList.find((s) => s.id === sid);
      const entry = map.get(sid) || {
        staffId: sid,
        name: member ? member.name : sid === 'unassigned' ? 'Counter / Self-Order' : sid,
        role: member ? member.role : 'STAFF',
        ordersCount: 0,
        cancelledCount: 0,
        discounts: 0,
        totalSales: 0,
      };
      if (ord.status === 'CANCELLED') {
        entry.cancelledCount += 1;
      } else {
        entry.ordersCount += 1;
        entry.discounts += ord.discountAmount || 0;
        entry.totalSales += ord.totalAmount || 0;
      }
      map.set(sid, entry);
    }

    const rows = Array.from(map.values());
    const grandTotal = rows.reduce((s, r) => s + r.totalSales, 0);
    return rows
      .map((r) => ({
        ...r,
        discounts: Math.round(r.discounts * 100) / 100,
        totalSales: Math.round(r.totalSales * 100) / 100,
        averageOrderValue:
          r.ordersCount > 0 ? Math.round((r.totalSales / r.ordersCount) * 100) / 100 : 0,
        sharePct: grandTotal > 0 ? Math.round((r.totalSales / grandTotal) * 100) : 0,
      }))
      .sort((a, b) => b.totalSales - a.totalSales);
  });

  effectiveDailyClosing = computed(() => {
    const remote = this.backendDailyClosing();
    if (remote && remote.sales) {
      const sales = remote.sales || {};
      const col = remote.collections || {};
      const ref = remote.refunds || {};
      const rec = remote.receivables || {};
      const inv = remote.inventory || {};
      const p = (v: any) => Math.round((Number(v || 0) / 100) * 100) / 100;
      const totalCol = p(col.total_collections_paise);
      const totalRef = p(ref.total_refunds_paise);
      const netCol =
        remote.net_collections_paise !== undefined
          ? p(remote.net_collections_paise)
          : Math.round((totalCol - totalRef) * 100) / 100;
      const staffPerf = Array.isArray(remote.staff_performance)
        ? remote.staff_performance.map((r: any) => ({
            staffId: r.staff_id || r.name,
            name: r.name || 'Staff',
            role: r.role || 'STAFF',
            ordersCount: Number(r.orders_count || 0),
            cancelledCount: Number(r.cancelled_orders_count || 0),
            totalSales: p(r.total_sales_paise),
            averageOrderValue: p(r.average_order_value_paise),
          }))
        : [];
      return {
        grossSales: p(sales.gross_sales_paise),
        totalDiscounts: p(sales.total_discount_paise),
        totalTax: p(sales.total_tax_paise),
        serviceChargeAndRoundOff:
          p(sales.total_service_charge_paise) + p(sales.total_round_off_paise),
        netSales: p(sales.net_sales_paise),
        orderCount: Number(sales.order_count || 0),
        cashCollections: p(col.cash_collections_paise),
        upiCollections: p(col.upi_collections_paise),
        otherCollections: p(col.card_collections_paise) + p(col.other_collections_paise),
        totalCollections: totalCol,
        totalRefunds: totalRef,
        completedRefundCount: Number(ref.completed_refund_count || 0),
        netCollections: netCol,
        outstandingReceivables: p(rec.total_receivables_paise),
        cogs: p(inv.cogs_paise ?? inv.food_cost_paise),
        grossProfit: p(inv.gross_profit_paise),
        grossMarginPct: Number(inv.gross_margin_percent || 0),
        wastageCost: p(inv.wastage_cost_paise),
        staffPerformance: staffPerf,
      };
    }

    // Fallback: compute from client state for the selected closingDate
    const dStr = this.closingDate();
    const dayRange: DateRangeFilter = computeDateRange('custom', dStr, dStr);
    const daySummary = calculateFinancialSummary(
      this.orders(),
      this.mock.splitBills(),
      this.mock.refunds(),
      dayRange,
    );
    const dayOrders = this.orders().filter((o) => isTimestampInRange(o.createdAt, dayRange));
    const dayMovements = this.mock
      .stockMovements()
      .filter((m) => isTimestampInRange(m.timestamp, dayRange));
    const dayWastage = calculateWastageSummary(dayMovements, this.mock.ingredients());
    const dayCogs = calculateCogsSummary(
      dayOrders.filter(
        (o) => o.status === 'DISPATCHED' || o.status === 'SERVED' || o.status === 'COMPLETED',
      ),
      this.mock.recipes(),
      this.mock.ingredients(),
      this.mock.splitBills(),
      this.mock.refunds(),
      dayMovements,
      dayRange,
    );

    let cash = 0;
    let upi = 0;
    let other = 0;
    for (const o of dayOrders) {
      if (o.status === 'CANCELLED') continue;
      if (o.paymentStatus === 'PAID' || o.paymentStatus === 'REFUNDED') {
        const m = (o.paymentMethod || 'UPI').toUpperCase();
        if (m === 'CASH') cash += o.totalAmount || 0;
        else if (m === 'UPI') upi += o.totalAmount || 0;
        else other += o.totalAmount || 0;
      }
    }

    return {
      grossSales: daySummary.grossSales,
      totalDiscounts: daySummary.totalDiscounts,
      totalTax: daySummary.netTax,
      serviceChargeAndRoundOff: 0,
      netSales: daySummary.netSales,
      orderCount: dayOrders.filter((o) => o.status !== 'CANCELLED').length,
      cashCollections: Math.round(cash * 100) / 100,
      upiCollections: Math.round(upi * 100) / 100,
      otherCollections: Math.round(other * 100) / 100,
      totalCollections: daySummary.collectedRevenue,
      totalRefunds: daySummary.totalRefunds,
      completedRefundCount: daySummary.completedRefundsCount,
      netCollections: daySummary.netCollections,
      outstandingReceivables: daySummary.outstandingReceivables,
      cogs: dayCogs.totalCogs,
      grossProfit: dayCogs.grossProfit,
      grossMarginPct: dayCogs.grossMarginPercentage,
      wastageCost: dayWastage.totalWastageValue,
      staffPerformance: this.staffReconciliation(),
    };
  });

  loadDailyClosingReport(): void {
    const dStr = this.closingDate();
    if (!dStr) return;
    this.isClosingLoading.set(true);
    this.dataService.fetchDailyClosingReport(dStr).subscribe({
      next: (res) => {
        this.backendDailyClosing.set(res?.data || res || null);
        this.isClosingLoading.set(false);
      },
      error: () => {
        this.backendDailyClosing.set(null);
        this.isClosingLoading.set(false);
      },
    });
  }

  refreshStaffPerformance(): void {
    const dr = this.dateRange();
    if (!dr.isValid) return;
    const startIso = new Date(dr.startMs).toISOString();
    const endIso = new Date(dr.endMs).toISOString();
    this.dataService.fetchStaffPerformanceReport(startIso, endIso).subscribe({
      next: (res: any) => {
        const rows = Array.isArray(res) ? res : res?.data || [];
        this.backendStaffPerf.set(rows);
        this.toastService.success('Staff reconciliation metrics synced');
      },
      error: () => {
        this.backendStaffPerf.set(null);
        this.toastService.info('Using local order data for staff reconciliation');
      },
    });
  }

  exportReport(): void {
    const lines: string[] = [
      'Section,Metric,Value,Extra',
      `Summary,Date Range Window,"${this.dateRange().label}",`,
      `Summary,Gross Sales,${this.grossSales()},`,
      `Summary,Promotional Discounts,${this.totalDiscounts()},`,
      `Summary,Net Sales,${this.netSales()},`,
      `Summary,Collected Revenue,${this.collectedRevenue()},`,
      `Summary,Completed Refunds,${this.totalRefunds()},`,
      `Summary,Net Collections (Payments - Refunds),${this.netCollections()},`,
      `Summary,Outstanding Receivables,${this.outstandingReceivables()},`,
      `Summary,Fulfilled Orders Count,${this.fulfilledOrdersCount()},`,
      `Summary,Settled Orders Count,${this.paidOrdersCount()},`,
      `Summary,Recipe COGS,${this.cogsSummary().totalCogs},`,
      `Summary,Gross Profit,${this.cogsSummary().grossProfit},`,
      `Summary,Gross Margin Pct,${this.cogsSummary().grossMarginPercentage}%,`,
      `Summary,Inventory Wastage Value,${this.wastageSummary().totalWastageValue},`,
      `Summary,Net Taxes After Refunds,${this.totalTaxCollected()},`,
    ];

    for (const mode of this.paymentBreakdown()) {
      lines.push(
        `Payment Mode,"${mode.name}",${mode.amount},${mode.count} settled (${mode.percentage}%)`,
      );
    }
    for (const cat of this.categoryBreakdown()) {
      lines.push(`Category,"${cat.name}",${cat.amount},${cat.quantity} sold (${cat.percentage}%)`);
    }
    for (const st of this.staffReconciliation()) {
      lines.push(
        `Staff Reconciliation,"${st.name} (${st.role})",${st.totalSales},${st.ordersCount} orders / ${st.cancelledCount} cancelled`,
      );
    }
    for (const rs of this.wastageSummary().byReason) {
      lines.push(
        `Wastage Reason,"${this.formatReasonLabel(rs.reason)}",${rs.totalValue},${rs.movementCount} events`,
      );
    }

    if (this.activeReportTab() === 'closing') {
      const c = this.effectiveDailyClosing();
      lines.push(`Daily Closing (${this.closingDate()}),Gross Sales,${c.grossSales},`);
      lines.push(`Daily Closing (${this.closingDate()}),Net Collections,${c.netCollections},`);
      lines.push(`Daily Closing (${this.closingDate()}),Refunds,${c.totalRefunds},`);
      lines.push(`Daily Closing (${this.closingDate()}),Wastage,${c.wastageCost},`);
    }

    const csvContent = 'data:text/csv;charset=utf-8,' + lines.join('\n');
    const encodedUri = encodeURI(csvContent);
    const link = document.createElement('a');
    link.setAttribute('href', encodedUri);
    link.setAttribute(
      'download',
      `GuruKripa_Dhaba_Report_${this.activeReportTab()}_${new Date().toISOString().slice(0, 10)}.csv`,
    );
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);

    this.toastService.success('Exported Report to CSV');
  }

  printReport(): void {
    window.print();
  }

  // =========================================================================
  // Phase 8: Expenses, Cash Drawer & P&L Accounting
  // =========================================================================
  readonly isOpsBusy = signal<boolean>(false);
  readonly expenses = signal<ExpenseDto[]>([]);
  readonly currentDrawer = signal<CashDrawerSessionDto | null>(null);
  readonly cashDrawerHistory = signal<CashDrawerSessionDto[]>([]);
  readonly pnlReport = signal<PnlReportDto | null>(null);

  readonly totalExpensesRupees = computed(
    () => this.expenses().reduce((sum, e) => sum + (e.amount_paise || 0), 0) / 100,
  );

  expenseForm = {
    category: 'SUPPLIES',
    description: '',
    amountRupees: 0,
    payment_method: 'CASH',
    expense_date: formatLocalDate(new Date()),
    vendor_name: '',
  };

  openDrawerForm = { openingFloatRupees: 0, notes: '' };
  movementForm: {
    movement_type: 'CASH_IN' | 'CASH_OUT' | 'SAFE_DROP' | 'PETTY_CASH';
    amountRupees: number;
    reason: string;
  } = { movement_type: 'PETTY_CASH', amountRupees: 0, reason: '' };
  closeDrawerForm = { actualClosingRupees: 0, notes: '' };

  readonly closeDrawerDiscrepancyRupees = computed(() => {
    const expected = (this.currentDrawer()?.expected_closing_paise || 0) / 100;
    return (this.closeDrawerForm.actualClosingRupees || 0) - expected;
  });

  private getRangeQueryParams(): { start_date?: string; end_date?: string } {
    const dr = this.dateRange();
    if (dr.preset === 'all' || !dr.isValid) return {};
    return {
      ...(dr.startDate ? { start_date: dr.startDate } : {}),
      ...(dr.endDate ? { end_date: dr.endDate } : {}),
    };
  }

  loadExpenses(): void {
    this.api.get<ExpenseDto[]>('/expenses', this.getRangeQueryParams()).subscribe({
      next: (list) => this.expenses.set(list || []),
      error: (err) => this.toastService.error(err?.message || 'Failed to load expenses'),
    });
  }

  createExpense(): void {
    const amountPaise = Math.round((this.expenseForm.amountRupees || 0) * 100);
    if (!this.expenseForm.description.trim() || amountPaise <= 0) {
      this.toastService.error('Description and positive amount are required');
      return;
    }
    this.isOpsBusy.set(true);
    this.api
      .post<ExpenseDto>('/expenses', {
        category: this.expenseForm.category,
        description: this.expenseForm.description.trim(),
        amount_paise: amountPaise,
        payment_method: this.expenseForm.payment_method,
        expense_date: this.expenseForm.expense_date || formatLocalDate(new Date()),
        vendor_name: this.expenseForm.vendor_name.trim() || null,
      })
      .subscribe({
        next: () => {
          this.isOpsBusy.set(false);
          this.expenseForm.description = '';
          this.expenseForm.amountRupees = 0;
          this.expenseForm.vendor_name = '';
          this.toastService.success('Expense recorded');
          this.loadExpenses();
        },
        error: (err) => {
          this.isOpsBusy.set(false);
          this.toastService.error(err?.message || 'Failed to record expense');
        },
      });
  }

  deleteExpense(id: string): void {
    this.isOpsBusy.set(true);
    this.api.delete<null>(`/expenses/${id}`).subscribe({
      next: () => {
        this.isOpsBusy.set(false);
        this.toastService.success('Expense deleted');
        this.loadExpenses();
      },
      error: (err) => {
        this.isOpsBusy.set(false);
        this.toastService.error(err?.message || 'Failed to delete expense');
      },
    });
  }

  loadCashDrawer(): void {
    this.api.get<CashDrawerSessionDto | null>('/cash-drawer/current').subscribe({
      next: (session) => {
        this.currentDrawer.set(session);
        if (session) {
          this.closeDrawerForm.actualClosingRupees = session.expected_closing_paise / 100;
        }
      },
      error: (err) => this.toastService.error(err?.message || 'Failed to load current cash drawer'),
    });
    this.api.get<CashDrawerSessionDto[]>('/cash-drawer/history').subscribe({
      next: (list) => this.cashDrawerHistory.set(list || []),
      error: () => {},
    });
  }

  openCashShift(): void {
    this.isOpsBusy.set(true);
    this.api
      .post<CashDrawerSessionDto>('/cash-drawer/open', {
        opening_float_paise: Math.round((this.openDrawerForm.openingFloatRupees || 0) * 100),
        notes: this.openDrawerForm.notes.trim() || null,
      })
      .subscribe({
        next: () => {
          this.isOpsBusy.set(false);
          this.openDrawerForm = { openingFloatRupees: 0, notes: '' };
          this.toastService.success('Cash shift opened');
          this.loadCashDrawer();
        },
        error: (err) => {
          this.isOpsBusy.set(false);
          this.toastService.error(err?.message || 'Failed to open cash shift');
        },
      });
  }

  recordCashMovement(): void {
    const amountPaise = Math.round((this.movementForm.amountRupees || 0) * 100);
    if (amountPaise <= 0 || !this.movementForm.reason.trim()) {
      this.toastService.error('Positive amount and reason are required');
      return;
    }
    this.isOpsBusy.set(true);
    this.api
      .post<CashMovementDto>('/cash-drawer/movement', {
        movement_type: this.movementForm.movement_type,
        amount_paise: amountPaise,
        reason: this.movementForm.reason.trim(),
      })
      .subscribe({
        next: () => {
          this.isOpsBusy.set(false);
          this.movementForm.amountRupees = 0;
          this.movementForm.reason = '';
          this.toastService.success('Cash movement recorded');
          this.loadCashDrawer();
        },
        error: (err) => {
          this.isOpsBusy.set(false);
          this.toastService.error(err?.message || 'Failed to record cash movement');
        },
      });
  }

  closeCashShift(): void {
    this.isOpsBusy.set(true);
    this.api
      .post<CashDrawerSessionDto>('/cash-drawer/close', {
        actual_closing_paise: Math.round((this.closeDrawerForm.actualClosingRupees || 0) * 100),
        notes: this.closeDrawerForm.notes.trim() || null,
      })
      .subscribe({
        next: () => {
          this.isOpsBusy.set(false);
          this.closeDrawerForm = { actualClosingRupees: 0, notes: '' };
          this.toastService.success('Cash shift closed');
          this.loadCashDrawer();
        },
        error: (err) => {
          this.isOpsBusy.set(false);
          this.toastService.error(err?.message || 'Failed to close cash shift');
        },
      });
  }

  loadPnlReport(): void {
    this.api.get<PnlReportDto>('/reports/pnl', this.getRangeQueryParams()).subscribe({
      next: (pnl) => this.pnlReport.set(pnl),
      error: (err) => this.toastService.error(err?.message || 'Failed to load P&L report'),
    });
  }
}
