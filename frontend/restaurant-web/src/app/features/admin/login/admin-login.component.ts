import { Component, inject, signal, OnInit } from '@angular/core';
import { CommonModule } from '@angular/common';
import { RouterModule, Router, ActivatedRoute } from '@angular/router';
import { FormsModule } from '@angular/forms';
import { AdminAuthService } from '../../../core/services/admin-auth.service';
import { ToastService } from '../../../core/services/toast.service';

@Component({
  selector: 'app-admin-login',
  standalone: true,
  imports: [CommonModule, RouterModule, FormsModule],
  template: `
    <div class="login-page">
      <!--
        From Uiverse.io by Yaya12085 - https://uiverse.io/Yaya12085/perfect-skunk-19
        MIT License, Copyright (c) Yaya12085 (Yaya Mohamed)
      -->
      <div class="login-bg-pattern" aria-hidden="true"></div>
      <div class="login-card">
        <div class="brand-crest">
          <img src="/logo.svg" alt="Restaurant Logo" class="brand-logo-img" />
        </div>

        <h1 class="brand-title">GuruKripa Dhaba</h1>
        <p class="brand-sub">Restaurant Operations & CRM Terminal</p>

        <div class="customer-warning-box">
          <i class="ph ph-shield-check"></i>
          <div>
            <strong>{{ firstAdmin() ? 'Create the first administrator' : 'Staff sign in' }}</strong>
            <p>
              {{
                firstAdmin()
                  ? 'Choose an admin password with at least 12 characters.'
                  : 'Use your local staff ID and password.'
              }}
            </p>
          </div>
        </div>

        <form (ngSubmit)="handleLogin()" class="login-form">
          <div class="form-group">
            <label class="form-label" for="loginId">Admin / Staff Access ID</label>
            <div class="input-container">
              <i class="ph ph-identification-badge input-icon"></i>
              <input
                id="loginId"
                [readonly]="firstAdmin()"
                type="text"
                class="form-input with-icon"
                placeholder="e.g. admin or assigned staff ID"
                [(ngModel)]="loginId"
                name="loginId"
                autocomplete="username"
                [disabled]="isLoading()"
                required
              />
            </div>
            <span class="hint-text">Enter your Admin username/email or assigned Staff ID</span>
          </div>

          <div class="form-group">
            <label class="form-label" for="staffPassword">Secret Access Password</label>
            <div class="input-container">
              <i class="ph ph-lock-key input-icon"></i>
              <input
                id="staffPassword"
                [type]="showPassword() ? 'text' : 'password'"
                class="form-input with-icon with-action"
                placeholder="Enter password on this till"
                [(ngModel)]="password"
                name="password"
                autocomplete="current-password"
                [disabled]="isLoading()"
                required
              />
              <button
                type="button"
                class="icon-action-btn"
                (click)="togglePasswordVisibility()"
                [attr.aria-label]="showPassword() ? 'Hide password' : 'Show password'"
              >
                <i
                  class="ph"
                  [class.ph-eye]="!showPassword()"
                  [class.ph-eye-slash]="showPassword()"
                ></i>
              </button>
            </div>
            <span class="hint-text"
              >Admin password on this till; assigned staff use their secret password</span
            >
          </div>

          @if (firstAdmin()) {
            <div class="form-group">
              <label class="form-label" for="adminPhone">Admin WhatsApp Mobile Number</label>
              <div class="input-container">
                <i class="ph ph-whatsapp-logo input-icon"></i>
                <input
                  id="adminPhone"
                  type="tel"
                  class="form-input with-icon"
                  placeholder="e.g. 919876543210"
                  [(ngModel)]="adminPhone"
                  name="adminPhone"
                  [disabled]="isLoading()"
                  required
                />
              </div>
              <span class="hint-text"
                >Include country code (used for WhatsApp OTP password recovery)</span
              >
            </div>
          }

          @if (errorMessage()) {
            <div class="error-msg">
              <i class="ph ph-warning-circle"></i>
              <span>{{ errorMessage() }}</span>
            </div>
          }

          <button
            type="submit"
            class="btn btn-primary submit-btn"
            [disabled]="
              isLoading() ||
              !loginId.trim() ||
              !password.trim() ||
              (firstAdmin() && !adminPhone.trim())
            "
          >
            @if (isLoading()) {
              <i class="ph ph-spinner ph-spin"></i>
              <span>Verifying with Supabase...</span>
            } @else {
              <i class="ph ph-lock-key-open"></i>
              <span>{{ firstAdmin() ? 'Create Admin Account' : 'Unlock Staff Console' }}</span>
            }
          </button>

          @if (!firstAdmin()) {
            <button
              type="button"
              class="forgot-link-btn"
              (click)="openForgotModal()"
              [disabled]="isLoading()"
            >
              Forgot Admin Password?
            </button>
          }
        </form>
      </div>

      @if (showForgotModal()) {
        <div class="modal-backdrop" (click)="closeForgotModal()">
          <div
            class="forgot-modal"
            (click)="$event.stopPropagation()"
            role="dialog"
            aria-modal="true"
            aria-labelledby="forgotModalTitle"
          >
            <div class="forgot-modal-header">
              <div>
                <h2 id="forgotModalTitle">Reset Admin Password</h2>
                <p>Verify via WhatsApp OTP sent to the registered admin number</p>
              </div>
              <button
                type="button"
                class="icon-close-btn"
                (click)="closeForgotModal()"
                aria-label="Close"
              >
                <i class="ph ph-x"></i>
              </button>
            </div>

            @if (forgotStep() === 'request') {
              <form (ngSubmit)="sendForgotOtp()" class="login-form">
                <div class="form-group">
                  <label class="form-label" for="forgotLoginId">Admin Access ID</label>
                  <div class="input-container">
                    <i class="ph ph-user-gear input-icon"></i>
                    <input
                      id="forgotLoginId"
                      type="text"
                      class="form-input with-icon"
                      placeholder="admin"
                      [(ngModel)]="forgotLoginId"
                      name="forgotLoginId"
                      [disabled]="forgotLoading()"
                      required
                    />
                  </div>
                </div>
                @if (forgotError()) {
                  <div class="error-msg">
                    <i class="ph ph-warning-circle"></i>
                    <span>{{ forgotError() }}</span>
                  </div>
                }
                <button
                  type="submit"
                  class="btn btn-primary submit-btn"
                  [disabled]="forgotLoading()"
                >
                  <i class="ph ph-whatsapp-logo"></i>
                  <span>{{ forgotLoading() ? 'Sending OTP...' : 'Send OTP to WhatsApp' }}</span>
                </button>
              </form>
            }

            @if (forgotStep() === 'verify') {
              <form (ngSubmit)="verifyForgotOtp()" class="login-form">
                <div class="otp-info-banner">
                  <i class="ph ph-whatsapp-logo"></i>
                  <span
                    >OTP sent to WhatsApp number <strong>{{ maskedPhone() }}</strong></span
                  >
                </div>
                <div class="form-group">
                  <label class="form-label" for="forgotOtp">6-Digit OTP</label>
                  <div class="input-container">
                    <i class="ph ph-key input-icon"></i>
                    <input
                      id="forgotOtp"
                      type="text"
                      inputmode="numeric"
                      maxlength="6"
                      class="form-input with-icon"
                      placeholder="Enter 6-digit OTP"
                      [(ngModel)]="forgotOtp"
                      name="forgotOtp"
                      [disabled]="forgotLoading()"
                      required
                    />
                  </div>
                </div>
                @if (forgotError()) {
                  <div class="error-msg">
                    <i class="ph ph-warning-circle"></i>
                    <span>{{ forgotError() }}</span>
                  </div>
                }
                <button
                  type="submit"
                  class="btn btn-primary submit-btn"
                  [disabled]="forgotLoading() || forgotOtp.trim().length !== 6"
                >
                  <span>{{ forgotLoading() ? 'Verifying...' : 'Verify OTP' }}</span>
                </button>
                <button
                  type="button"
                  class="forgot-link-btn"
                  (click)="sendForgotOtp()"
                  [disabled]="forgotLoading()"
                >
                  Resend OTP
                </button>
              </form>
            }

            @if (forgotStep() === 'reset') {
              <form (ngSubmit)="submitNewPassword()" class="login-form">
                <div class="form-group">
                  <label class="form-label" for="forgotNewPassword">New Admin Password</label>
                  <div class="input-container">
                    <i class="ph ph-lock-key input-icon"></i>
                    <input
                      id="forgotNewPassword"
                      [type]="showForgotPassword() ? 'text' : 'password'"
                      class="form-input with-icon with-action"
                      placeholder="At least 12 characters"
                      [(ngModel)]="forgotNewPassword"
                      name="forgotNewPassword"
                      [disabled]="forgotLoading()"
                      required
                    />
                    <button
                      type="button"
                      class="icon-action-btn"
                      (click)="showForgotPassword.set(!showForgotPassword())"
                    >
                      <i
                        class="ph"
                        [class.ph-eye]="!showForgotPassword()"
                        [class.ph-eye-slash]="showForgotPassword()"
                      ></i>
                    </button>
                  </div>
                </div>
                <div class="form-group">
                  <label class="form-label" for="forgotConfirmPassword">Confirm New Password</label>
                  <div class="input-container">
                    <i class="ph ph-lock-key input-icon"></i>
                    <input
                      id="forgotConfirmPassword"
                      [type]="showForgotPassword() ? 'text' : 'password'"
                      class="form-input with-icon"
                      placeholder="Re-enter new password"
                      [(ngModel)]="forgotConfirmPassword"
                      name="forgotConfirmPassword"
                      [disabled]="forgotLoading()"
                      required
                    />
                  </div>
                </div>
                @if (forgotError()) {
                  <div class="error-msg">
                    <i class="ph ph-warning-circle"></i>
                    <span>{{ forgotError() }}</span>
                  </div>
                }
                <button
                  type="submit"
                  class="btn btn-primary submit-btn"
                  [disabled]="
                    forgotLoading() ||
                    forgotNewPassword.trim().length < 12 ||
                    forgotNewPassword.trim() !== forgotConfirmPassword.trim()
                  "
                >
                  <span>{{ forgotLoading() ? 'Updating...' : 'Save New Password' }}</span>
                </button>
              </form>
            }
          </div>
        </div>
      }
    </div>
  `,
  styles: [
    `
      .login-page {
        min-height: 100vh;
        display: flex;
        align-items: center;
        justify-content: center;
        background: var(--color-onyx);
        padding: 24px;
        position: relative;

        &::before {
          content: '';
          position: absolute;
          inset: 0;
          background: radial-gradient(circle at center, rgba(194, 24, 7, 0.15) 0%, transparent 70%);
          pointer-events: none;
        }
      }

      /* From Uiverse.io by Yaya12085 - https://uiverse.io/Yaya12085/perfect-skunk-19 */
      /* MIT License, Copyright (c) Yaya12085 (Yaya Mohamed) */
      .login-bg-pattern {
        position: absolute;
        inset: 0;
        width: 100%;
        height: 100%;
        background: repeating-radial-gradient(
          circle,
          rgba(128, 128, 128, 0.18),
          rgba(128, 128, 128, 0.18) 5px,
          transparent 6px
        );
        background-size: 30px 30px;
        pointer-events: none;
      }

      .login-card {
        width: 100%;
        max-width: 440px;
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-lg);
        padding: 36px 32px;
        box-shadow: 0 20px 40px rgba(0, 0, 0, 0.4);
        position: relative;
        z-index: 1;
        text-align: center;
      }

      .brand-crest {
        width: 64px;
        height: 64px;
        border-radius: 50%;
        background: transparent;
        display: flex;
        align-items: center;
        justify-content: center;
        margin: 0 auto 16px;
        overflow: hidden;
      }

      .brand-logo-img {
        width: 100%;
        height: 100%;
        object-fit: contain;
        display: block;
      }

      .brand-title {
        font-family: var(--font-display);
        font-size: 1.5rem;
        font-weight: 700;
        color: var(--color-text-primary);
        margin-bottom: 4px;
      }

      .brand-sub {
        font-size: 0.8125rem;
        color: var(--color-text-muted);
        margin-bottom: 20px;
        letter-spacing: 0.05em;
        text-transform: uppercase;
      }

      .customer-warning-box {
        background: rgba(46, 125, 50, 0.08);
        border: 1px solid rgba(46, 125, 50, 0.25);
        border-radius: var(--radius-sm);
        padding: 12px 14px;
        display: flex;
        align-items: flex-start;
        gap: 12px;
        text-align: left;
        margin-bottom: 20px;
        font-size: 0.8125rem;

        i {
          font-size: 1.35rem;
          color: #2e7d32;
          flex-shrink: 0;
          margin-top: 1px;
        }

        strong {
          color: var(--color-text-primary);
          display: block;
        }

        p {
          margin: 2px 0 0;
          color: var(--color-text-secondary);
          line-height: 1.35;
        }
      }

      .login-form {
        text-align: left;
        display: flex;
        flex-direction: column;
        gap: 16px;
      }

      .input-container {
        position: relative;
        display: flex;
        align-items: center;
      }

      .input-icon {
        position: absolute;
        left: 12px;
        font-size: 1.15rem;
        color: var(--color-text-muted);
        pointer-events: none;
      }

      .form-input.with-icon {
        padding-left: 38px;
      }

      .form-input.with-action {
        padding-right: 40px;
      }

      .icon-action-btn {
        position: absolute;
        right: 10px;
        background: transparent;
        border: none;
        color: var(--color-text-muted);
        cursor: pointer;
        padding: 4px 6px;
        border-radius: 4px;
        font-size: 1.15rem;
        display: flex;
        align-items: center;
        justify-content: center;

        &:hover {
          color: var(--color-text-primary);
        }
      }

      .hint-text {
        display: block;
        margin-top: 5px;
        font-size: 0.75rem;
        color: var(--color-text-muted);
      }

      .error-msg {
        background: var(--color-danger-bg, rgba(220, 38, 38, 0.1));
        border: 1px solid var(--color-danger, #dc2626);
        color: var(--color-danger, #dc2626);
        border-radius: var(--radius-sm);
        padding: 10px 12px;
        font-size: 0.8125rem;
        display: flex;
        align-items: center;
        gap: 8px;
        text-align: left;
      }

      .submit-btn {
        width: 100%;
        padding: 12px;
        font-size: 0.9375rem;
        font-weight: 700;
        margin-top: 6px;
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
      }

      .forgot-link-btn {
        background: transparent;
        border: none;
        color: var(--color-text-secondary);
        font-size: 0.8125rem;
        font-weight: 600;
        cursor: pointer;
        padding: 4px;
        text-align: center;
        text-decoration: underline;

        &:hover:not(:disabled) {
          color: var(--color-text-primary);
        }
      }

      .modal-backdrop {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.72);
        backdrop-filter: blur(4px);
        display: flex;
        align-items: center;
        justify-content: center;
        padding: 20px;
        z-index: 50;
      }

      .forgot-modal {
        width: 100%;
        max-width: 420px;
        background: var(--color-surface);
        border: 1px solid var(--color-border);
        border-radius: var(--radius-lg);
        padding: 24px;
        box-shadow: 0 24px 48px rgba(0, 0, 0, 0.5);
        text-align: left;
      }

      .forgot-modal-header {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 12px;
        margin-bottom: 18px;

        h2 {
          font-size: 1.15rem;
          font-weight: 700;
          color: var(--color-text-primary);
          margin: 0;
        }

        p {
          font-size: 0.8rem;
          color: var(--color-text-muted);
          margin: 4px 0 0;
        }
      }

      .icon-close-btn {
        background: transparent;
        border: 1px solid var(--color-border);
        color: var(--color-text-secondary);
        border-radius: var(--radius-sm);
        width: 30px;
        height: 30px;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
      }

      .otp-info-banner {
        background: rgba(37, 211, 102, 0.1);
        border: 1px solid rgba(37, 211, 102, 0.3);
        color: var(--color-text-primary);
        border-radius: var(--radius-sm);
        padding: 10px 12px;
        font-size: 0.8125rem;
        display: flex;
        align-items: center;
        gap: 8px;

        i {
          color: #25d366;
          font-size: 1.1rem;
        }
      }
    `,
  ],
})
export class AdminLoginComponent implements OnInit {
  private auth = inject(AdminAuthService);
  private toastService = inject(ToastService);
  private router = inject(Router);
  private route = inject(ActivatedRoute);

  loginId = '';
  password = '';
  adminPhone = '';
  showPassword = signal<boolean>(false);
  isLoading = signal<boolean>(false);
  errorMessage = signal<string>('');

  firstAdmin = signal(false);

  showForgotModal = signal<boolean>(false);
  forgotStep = signal<'request' | 'verify' | 'reset'>('request');
  forgotLoginId = 'admin';
  forgotOtp = '';
  forgotNewPassword = '';
  forgotConfirmPassword = '';
  maskedPhone = signal<string>('');
  forgotLoading = signal<boolean>(false);
  forgotError = signal<string>('');
  showForgotPassword = signal<boolean>(false);

  ngOnInit(): void {
    this.auth.firstAdminRequired().subscribe({
      next: (status) => {
        this.firstAdmin.set(status.required);
        if (status.required) this.loginId = 'admin';
      },
      error: () => {},
    });
    if (this.route.snapshot.queryParamMap.get('expired') === 'true') {
      this.errorMessage.set('Your session has expired. Please log in again to continue.');
    }
  }

  togglePasswordVisibility(): void {
    this.showPassword.set(!this.showPassword());
  }

  handleLogin(): void {
    if (!this.loginId.trim() || !this.password.trim()) {
      this.errorMessage.set('Please provide both your Staff/Admin ID and secret password.');
      return;
    }

    this.isLoading.set(true);
    this.errorMessage.set('');

    this.auth
      .loginWithSupabase(
        this.loginId,
        this.password,
        this.firstAdmin(),
        this.firstAdmin() ? this.adminPhone : undefined,
      )
      .subscribe({
        next: (res) => {
          this.isLoading.set(false);
          if (res.success) {
            const role = res.user?.role || this.auth.staffRole();
            const name = res.user?.name || this.loginId;
            this.toastService.success(`Welcome, ${name}! (${role}) Access authorized.`);
            const targetRoute = this.auth.getDefaultRouteForRole();
            this.router.navigate([targetRoute]);
          } else {
            this.errorMessage.set(
              res.message ||
                'Invalid credentials. Please verify your ID and password on this till.',
            );
          }
        },
        error: () => {
          this.isLoading.set(false);
          this.errorMessage.set(
            'Authentication failed. Access is restricted to credentials on this till.',
          );
        },
      });
  }

  openForgotModal(): void {
    this.forgotLoginId = this.loginId.trim() || 'admin';
    this.forgotOtp = '';
    this.forgotNewPassword = '';
    this.forgotConfirmPassword = '';
    this.maskedPhone.set('');
    this.forgotError.set('');
    this.forgotStep.set('request');
    this.showForgotModal.set(true);
  }

  closeForgotModal(): void {
    if (!this.forgotLoading()) {
      this.showForgotModal.set(false);
    }
  }

  sendForgotOtp(): void {
    this.forgotLoading.set(true);
    this.forgotError.set('');
    this.auth.requestAdminOtp(this.forgotLoginId).subscribe((res) => {
      this.forgotLoading.set(false);
      if (res.success) {
        this.maskedPhone.set(res.maskedPhone || '****');
        this.forgotOtp = '';
        this.forgotStep.set('verify');
      } else {
        this.forgotError.set(res.message || 'Could not send OTP via WhatsApp.');
      }
    });
  }

  verifyForgotOtp(): void {
    this.forgotLoading.set(true);
    this.forgotError.set('');
    this.auth.verifyAdminOtp(this.forgotLoginId, this.forgotOtp).subscribe((res) => {
      this.forgotLoading.set(false);
      if (res.success) {
        this.forgotStep.set('reset');
      } else {
        this.forgotError.set(res.message || 'Invalid or expired OTP.');
      }
    });
  }

  submitNewPassword(): void {
    if (this.forgotNewPassword.trim() !== this.forgotConfirmPassword.trim()) {
      this.forgotError.set('Passwords do not match.');
      return;
    }
    this.forgotLoading.set(true);
    this.forgotError.set('');
    this.auth
      .resetAdminPasswordWithOtp(this.forgotLoginId, this.forgotOtp, this.forgotNewPassword)
      .subscribe((res) => {
        this.forgotLoading.set(false);
        if (res.success) {
          this.showForgotModal.set(false);
          this.loginId = this.forgotLoginId;
          this.password = '';
          this.toastService.success('Admin password updated. Sign in with your new password.');
        } else {
          this.forgotError.set(res.message || 'Could not reset admin password.');
        }
      });
  }
}
