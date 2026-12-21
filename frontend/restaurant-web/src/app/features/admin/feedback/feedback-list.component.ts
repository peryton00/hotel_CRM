import { Component, inject, signal, computed } from '@angular/core';
import { CommonModule } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { RestaurantDataService } from '../../../data-access/services/restaurant-data.service';
import { Feedback } from '../../../core/models/feedback.model';
import { ToastService } from '../../../core/services/toast.service';
import { EmptyStateComponent } from '../../../shared/components/empty-state/empty-state.component';

@Component({
  selector: 'app-feedback-list',
  standalone: true,
  imports: [CommonModule, FormsModule, EmptyStateComponent],
  template: `
    <div class="feedback-page">
      <div class="page-header">
        <div>
          <h1 class="heading-display">Guest Reviews & Feedback</h1>
          <p class="text-muted">View customer ratings, review comments, and send replies.</p>
        </div>

        <div class="rating-kpi-badge">
          <i class="ph ph-star text-gold"></i>
          <span class="rating-val">{{ averageRating() }} / 5.0</span>
          <span class="rating-count">({{ feedbacks().length }} Verified Reviews)</span>
        </div>
      </div>

      <div class="toolbar-card">
        <div class="toolbar-left">
          <div class="rating-filter-tabs">
            <button
              class="tab-btn"
              [class.active]="ratingFilter() === 0"
              (click)="ratingFilter.set(0)"
            >
              All Stars
              @if (!isLoading()) {
                ({{ feedbacks().length }})
              }
            </button>
            <button
              class="tab-btn"
              [class.active]="ratingFilter() === 5"
              (click)="ratingFilter.set(5)"
            >
              5 Stars
            </button>
            <button
              class="tab-btn"
              [class.active]="ratingFilter() === 4"
              (click)="ratingFilter.set(4)"
            >
              4 Stars
            </button>
          </div>
        </div>

        <div class="visibility-filter-tabs">
          <button
            class="tab-btn"
            [class.active]="visibilityFilter() === 'ALL'"
            (click)="visibilityFilter.set('ALL')"
          >
            All Visibility
          </button>
          <button
            class="tab-btn"
            [class.active]="visibilityFilter() === 'PUBLIC'"
            (click)="visibilityFilter.set('PUBLIC')"
          >
            <i class="ph ph-eye"></i>
            <span>Shown on Website</span>
          </button>
          <button
            class="tab-btn"
            [class.active]="visibilityFilter() === 'HIDDEN'"
            (click)="visibilityFilter.set('HIDDEN')"
          >
            <i class="ph ph-eye-slash"></i>
            <span>Hidden</span>
          </button>
        </div>
      </div>

      <div class="reviews-list">
        @if (isLoading()) {
          @for (i of [1, 2, 3]; track i) {
            <div class="review-card" style="display: flex; flex-direction: column; gap: 14px;">
              <div style="display: flex; justify-content: space-between; align-items: center;">
                <div style="display: flex; align-items: center; gap: 12px;">
                  <div
                    class="skeleton-base skeleton-circle"
                    style="width: 36px; height: 36px; border-radius: 50%;"
                  ></div>
                  <div style="display: flex; flex-direction: column; gap: 6px;">
                    <div
                      class="skeleton-base"
                      style="width: 120px; height: 16px; border-radius: 4px;"
                    ></div>
                    <div
                      class="skeleton-base"
                      style="width: 180px; height: 12px; border-radius: 4px;"
                    ></div>
                  </div>
                </div>
                <div
                  class="skeleton-base"
                  style="width: 100px; height: 18px; border-radius: 4px;"
                ></div>
              </div>
              <div
                class="skeleton-base"
                style="width: 85%; height: 14px; border-radius: 4px;"
              ></div>
              <div
                class="skeleton-base"
                style="width: 60%; height: 14px; border-radius: 4px;"
              ></div>
            </div>
          }
        } @else {
          @for (fb of filteredFeedbacks(); track fb.id) {
            <div class="review-card">
              <div class="review-header">
                <div class="guest-info">
                  <div class="avatar-sm">{{ fb.customerName.charAt(0) }}</div>
                  <div>
                    <h3 class="guest-name">{{ fb.customerName }}</h3>
                    <div class="order-ref">
                      Order {{ fb.orderNumber || 'Dine-In' }} •
                      {{ fb.createdAt | date: 'mediumDate' }}
                    </div>
                  </div>
                </div>

                <div class="header-right-actions">
                  <button
                    type="button"
                    class="btn-vis-toggle"
                    [class.is-public]="fb.isPublic"
                    (click)="toggleVisibility(fb)"
                    [title]="
                      fb.isPublic
                        ? 'Click to hide from customer website'
                        : 'Click to show on customer website'
                    "
                  >
                    <i
                      class="ph"
                      [class.ph-eye]="fb.isPublic"
                      [class.ph-eye-slash]="!fb.isPublic"
                    ></i>
                    <span>{{ fb.isPublic ? 'Public on Website' : 'Hidden from Website' }}</span>
                  </button>

                  <div class="stars-row">
                    @for (star of [1, 2, 3, 4, 5]; track star) {
                      <i
                        class="ph ph-star"
                        [class.text-gold]="star <= fb.rating"
                        [class.text-muted]="star > fb.rating"
                      ></i>
                    }
                  </div>
                </div>
              </div>

              <p class="review-comment">"{{ fb.comment }}"</p>

              @if (fb.adminResponse) {
                <div class="admin-reply-box">
                  <div class="reply-header">
                    <i class="ph ph-arrow-bend-down-right"></i>
                    <span>Response from General Manager Ranveer Brar:</span>
                  </div>
                  <p class="reply-text">{{ fb.adminResponse }}</p>
                </div>
              } @else {
                <div class="reply-action-row">
                  <button class="btn btn-secondary btn-sm" (click)="openReplyModal(fb)">
                    <i class="ph ph-chat-teardrop-text"></i>
                    <span>Reply to Feedback</span>
                  </button>
                </div>
              }
            </div>
          } @empty {
            <app-empty-state
              icon="ph-star"
              title="No Reviews Found"
              message="No guest reviews found for this rating filter."
            />
          }
        }
      </div>

      <!-- Manager Response Modal -->
      @if (respondingFeedback) {
        <div class="modal-overlay" (click)="onBackdropClick($event)">
          <div class="modal-card" role="dialog" aria-modal="true">
            <div class="modal-header">
              <h3 class="heading-card">Reply to {{ respondingFeedback.customerName }}</h3>
              <button class="close-btn" (click)="respondingFeedback = null">
                <i class="ph ph-x"></i>
              </button>
            </div>
            <div class="modal-body">
              <div class="original-quote">"{{ respondingFeedback.comment }}"</div>
              <div class="form-group">
                <label class="form-label">Official Response *</label>
                <textarea
                  class="form-textarea"
                  rows="3"
                  placeholder="Thank the guest for dining with us..."
                  [(ngModel)]="responseText"
                ></textarea>
              </div>
            </div>
            <div class="modal-footer">
              <button class="btn btn-secondary" (click)="respondingFeedback = null">Cancel</button>
              <button
                class="btn btn-primary"
                (click)="submitReply()"
                [disabled]="!responseText.trim()"
              >
                Publish Response
              </button>
            </div>
          </div>
        </div>
      }
    </div>
  `,
  styles: [
    `
      .feedback-page {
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

      .rating-kpi-badge {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        padding: 8px 16px;
        border-radius: var(--radius-sm);
      }

      .rating-val {
        font-weight: 800;
        font-size: 1.125rem;
      }
      .rating-count {
        font-size: 0.75rem;
        color: var(--color-text-muted);
      }

      .toolbar-card {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 14px 20px;
        display: flex;
        justify-content: space-between;
        align-items: center;
        flex-wrap: wrap;
        gap: 12px;
      }
      .toolbar-left,
      .visibility-filter-tabs {
        display: flex;
        gap: 8px;
        align-items: center;
        flex-wrap: wrap;
      }
      .header-right-actions {
        display: flex;
        align-items: center;
        gap: 14px;
        flex-wrap: wrap;
      }
      .btn-vis-toggle {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 5px 12px;
        border-radius: var(--radius-full);
        font-size: 0.75rem;
        font-weight: 700;
        cursor: pointer;
        border: 1px solid var(--color-border);
        background: var(--color-surface);
        color: var(--color-text-muted);
        transition: all var(--transition-fast);

        &:hover {
          border-color: var(--color-onyx);
          color: var(--color-text-primary);
        }

        &.is-public {
          background: rgba(34, 197, 94, 0.1);
          border-color: rgba(34, 197, 94, 0.35);
          color: var(--color-success);
        }
      }
      .rating-filter-tabs {
        display: flex;
        gap: 8px;
      }
      .tab-btn {
        padding: 8px 14px;
        font-size: 0.8125rem;
        font-weight: 600;
        color: var(--color-text-secondary);
        border-radius: var(--radius-sm);
        transition: all var(--transition-fast);
        &:hover {
          background: var(--color-bone-light);
        }
        &.active {
          background: var(--color-onyx);
          color: #ffffff;
        }
      }

      .reviews-list {
        display: flex;
        flex-direction: column;
        gap: 16px;
      }

      .review-card {
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-md);
        padding: 20px;
        display: flex;
        flex-direction: column;
        gap: 12px;
        box-shadow: var(--shadow-xs);
      }

      .review-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
      }
      .guest-info {
        display: flex;
        align-items: center;
        gap: 12px;
      }
      .avatar-sm {
        width: 36px;
        height: 36px;
        border-radius: 50%;
        background: var(--color-onyx);
        color: var(--color-gold);
        font-weight: 700;
        display: flex;
        align-items: center;
        justify-content: center;
      }
      .guest-name {
        font-size: 1rem;
        font-weight: 700;
      }
      .order-ref {
        font-size: 0.75rem;
        color: var(--color-text-muted);
      }

      .stars-row {
        display: flex;
        gap: 4px;
        font-size: 1.1rem;
      }
      .review-comment {
        font-size: 0.9375rem;
        color: var(--color-text-primary);
        line-height: 1.5;
        font-style: italic;
      }

      .admin-reply-box {
        background: var(--color-bone-light);
        border-left: 3px solid var(--color-crimson);
        border-radius: var(--radius-xs);
        padding: 12px 16px;
        margin-top: 4px;
      }

      .reply-header {
        display: flex;
        align-items: center;
        gap: 6px;
        font-size: 0.75rem;
        font-weight: 700;
        color: var(--color-crimson);
        margin-bottom: 4px;
      }
      .reply-text {
        font-size: 0.8125rem;
        color: var(--color-text-secondary);
      }

      .original-quote {
        background: var(--color-bone);
        padding: 12px;
        border-radius: var(--radius-xs);
        font-style: italic;
        font-size: 0.8125rem;
        margin-bottom: 14px;
      }

      .modal-header,
      .modal-footer {
        padding: 16px 20px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        border-bottom: 1px solid var(--color-border);
      }
      .modal-footer {
        border-bottom: none;
        border-top: 1px solid var(--color-border);
        justify-content: flex-end;
        gap: 12px;
      }
      .modal-body {
        padding: 20px;
      }
      .close-btn {
        font-size: 1.25rem;
        color: var(--color-text-muted);
        &:hover {
          color: var(--color-onyx);
        }
      }
    `,
  ],
})
export class FeedbackListComponent {
  private dataService = inject(RestaurantDataService);
  private mock = this.dataService;
  private toastService = inject(ToastService);

  constructor() {
    this.dataService.loadFeedback();
  }

  feedbacks = this.mock.feedbacks;
  averageRating = computed(() => {
    const reviews = this.feedbacks();
    return reviews.length
      ? (reviews.reduce((sum, review) => sum + review.rating, 0) / reviews.length).toFixed(2)
      : '—';
  });

  readonly isLoading = computed(
    () => this.feedbacks().length === 0 && !this.dataService.isInitialized(),
  );

  ratingFilter = signal<number>(0);
  visibilityFilter = signal<'ALL' | 'PUBLIC' | 'HIDDEN'>('ALL');

  respondingFeedback: Feedback | null = null;
  responseText = '';

  filteredFeedbacks = computed(() => {
    let list = this.feedbacks();
    if (this.ratingFilter() !== 0) {
      list = list.filter((f) => f.rating === this.ratingFilter());
    }
    if (this.visibilityFilter() === 'PUBLIC') {
      list = list.filter((f) => Boolean(f.isPublic));
    } else if (this.visibilityFilter() === 'HIDDEN') {
      list = list.filter((f) => !f.isPublic);
    }
    return list;
  });

  toggleVisibility(fb: Feedback): void {
    const nextVal = !fb.isPublic;
    this.mock.toggleFeedbackVisibility(fb.id, nextVal);
    this.toastService.info(
      nextVal
        ? `Review by ${fb.customerName} is now visible on the website`
        : `Review by ${fb.customerName} is now hidden from the website`,
    );
  }

  openReplyModal(fb: Feedback): void {
    this.respondingFeedback = fb;
    this.responseText = '';
  }

  submitReply(): void {
    if (!this.respondingFeedback || !this.responseText.trim()) return;

    const customerName = this.respondingFeedback.customerName;
    const res = this.mock.replyFeedback(this.respondingFeedback.id, this.responseText.trim());
    if (res.success) {
      this.toastService.success(`Response published for ${customerName}`);
      this.respondingFeedback = null;
    } else {
      this.toastService.error('Failed to publish response');
    }
  }

  onBackdropClick(event: MouseEvent): void {
    if ((event.target as HTMLElement).classList.contains('modal-overlay')) {
      this.respondingFeedback = null;
    }
  }
}
