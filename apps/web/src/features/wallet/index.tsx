/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import { useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { History, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { ConsoleDisclosure } from '@/components/layout/components/console-disclosure'
import { Button } from '@/components/ui/button'
import { commerceScope, hasPending } from '@/features/commerce/native-client'
import { useAuthUserRefresh } from '@/features/onboarding'
import { NativeWalletPromotions } from '@/features/promotions/native-wallet'
import { resetVoucherQueryKey } from '@/features/subscriptions/api'
import { NativeWalletSubscriptions } from '@/features/subscriptions/native-wallet'
import { useStatus } from '@/hooks/use-status'
import { useAuthStore } from '@/stores/auth-store'

import { AffiliateRewardsCard } from './components/affiliate-rewards-card'
import { BillingHistoryDialog } from './components/dialogs/billing-history-dialog'
import { NativeWalletCheckout } from './components/native-wallet-checkout'
import { SubscriptionResetVouchers } from './components/subscription-reset-vouchers'
import { WalletStatsCard } from './components/wallet-stats-card'
import { useCheckoutOwnerKey } from './hooks/use-checkout-scope'
import { walletProjection } from './lib/wallet-projection'
import { WalletTransferDialog } from './transfers/sender-dialog'
import type { UserWalletData } from './types'

import './wallet-layout.css'

interface WalletProps {
  initialShowHistory?: boolean
  initialTopupAmount?: number
  paymentReturn?: 'return' | 'cancel'
  preview?: boolean
}

export function Wallet(props: WalletProps) {
  const ownerKey = useCheckoutOwnerKey()
  return <NativeWallet key={ownerKey} {...props} />
}

function WeeklyDiscountLink() {
  const { status } = useStatus()
  const { t } = useTranslation()
  if (status?.backend_capabilities?.weekly_discounts !== true) return null
  return (
    <Button variant='ghost' render={<Link to='/weekly-discounts' />}>
      {t('Weekly discounts')}
    </Button>
  )
}

function NativeWallet({
  initialShowHistory = false,
  preview = false,
}: WalletProps) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const scope = commerceScope()
  const account = useAuthStore((state) => state.auth.user)
  const user = preview ? null : (account as UserWalletData | null)
  const projection = walletProjection(user)
  const nativeCreditsAvailable =
    user?.financial_projection_available === true &&
    projection.available !== null
  // Credit-denominated subscriptions and rewards do not require a fiat basis.
  // These facts permit loading the native workspaces, not authorizing a write:
  // their APIs still enforce the current session, plan, campaign and balance.
  // Recharge separately requires its provider catalog and explicit quote.
  const { refreshUser } = useAuthUserRefresh()
  const [pendingSections] = useState(() => {
    const scope = commerceScope()
    if (preview || !scope) return { subscriptions: false, rewards: false }
    try {
      return {
        subscriptions: [
          'subscription',
          'subscription-epay',
          'subscription-pancake',
          'subscription-stripe',
          'subscription-creem',
        ].some((area) => hasPending(scope, area)),
        rewards: hasPending(scope, 'rewards'),
      }
    } catch {
      // Let the existing recovery views explain inaccessible storage.
      return { subscriptions: true, rewards: true }
    }
  })
  const [historyOpen, setHistoryOpen] = useState(initialShowHistory)
  const [transferOpen, setTransferOpen] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [refreshFailed, setRefreshFailed] = useState(false)
  const [subscriptionRefresh, setSubscriptionRefresh] = useState(0)
  const refresh = async () => {
    setRefreshing(true)
    setRefreshFailed(!(await refreshUser()))
    setRefreshing(false)
    if (scope) {
      void queryClient.invalidateQueries({
        queryKey: resetVoucherQueryKey(scope),
        exact: true,
      })
    }
  }

  return (
    <>
      <SectionPageLayout>
        <SectionPageLayout.Title>
          <span className='whitespace-nowrap'>{t('Wallet')}</span>
        </SectionPageLayout.Title>
        <SectionPageLayout.Actions>
          <div className='flex flex-wrap justify-end gap-2'>
            {!preview && <WeeklyDiscountLink />}
            <Button
              variant='outline'
              disabled={preview}
              onClick={() => setHistoryOpen(true)}
            >
              <History className='size-4' aria-hidden='true' />
              {t('Order History')}
            </Button>
            <Button
              variant='outline'
              disabled={preview || refreshing}
              onClick={() => void refresh()}
            >
              <RefreshCw
                className={
                  refreshing ? 'size-4 motion-safe:animate-spin' : 'size-4'
                }
                aria-hidden='true'
              />
              {t('Refresh account status')}
            </Button>
          </div>
        </SectionPageLayout.Actions>
        <SectionPageLayout.Content>
          <div className='wallet-page mx-auto flex w-full max-w-6xl flex-col gap-5 pb-8 sm:gap-6'>
            {refreshFailed ? <p role='alert'>{t('Refresh failed')}</p> : null}
            <div className='wallet-overview-grid grid gap-5 sm:gap-6'>
              <WalletStatsCard
                user={user}
                balanceAction={
                  <Button
                    variant='outline'
                    disabled={
                      preview || !nativeCreditsAvailable || !commerceScope()
                    }
                    onClick={() => setTransferOpen(true)}
                  >
                    {t('Transfer')}
                  </Button>
                }
              />
              <div id='wallet-checkout' className='grid min-w-0 scroll-mt-4'>
                {nativeCreditsAvailable ? (
                  <NativeWalletCheckout onUpdated={() => void refresh()} />
                ) : (
                  <section className='wallet-checkout bg-card flex flex-col gap-5 rounded-2xl p-5 sm:p-6'>
                    <h2 className='text-xl font-semibold tracking-tight'>
                      {t('Add funds')}
                    </h2>
                    <p className='text-muted-foreground text-sm leading-7'>
                      {t(
                        'Wallet data is unavailable. Payments and transfers are disabled until it is restored.'
                      )}
                    </p>
                    <div className='mt-auto flex flex-wrap gap-2'>
                      <Button disabled>{t('Add funds')}</Button>
                      <Button variant='outline' disabled>
                        {t('Subscriptions')}
                      </Button>
                    </div>
                  </section>
                )}
              </div>
            </div>
            <div className='space-y-3'>
              {nativeCreditsAvailable ? (
                <>
                  <ConsoleDisclosure
                    id='subscription-plans'
                    deferMount
                    defaultOpen={pendingSections.subscriptions}
                    title={t('Subscriptions')}
                  >
                    <NativeWalletSubscriptions
                      refreshKey={subscriptionRefresh}
                      onUpdated={() => void refresh()}
                    />
                    {scope && (
                      <SubscriptionResetVouchers
                        scope={scope}
                        onRedeemed={() => {
                          setSubscriptionRefresh((version) => version + 1)
                          void refresh()
                        }}
                      />
                    )}
                  </ConsoleDisclosure>
                  <ConsoleDisclosure
                    id='wallet-rewards'
                    deferMount
                    defaultOpen={pendingSections.rewards}
                    title={t('Redemption Code')}
                  >
                    <NativeWalletPromotions onUpdated={() => void refresh()} />
                  </ConsoleDisclosure>
                </>
              ) : null}
              <ConsoleDisclosure
                id='referral-program'
                deferMount
                title={t('Referral Program')}
              >
                <AffiliateRewardsCard user={user} />
              </ConsoleDisclosure>
            </div>
          </div>
        </SectionPageLayout.Content>
      </SectionPageLayout>
      {!preview && transferOpen && (
        <WalletTransferDialog
          open={transferOpen}
          onOpenChange={setTransferOpen}
          onUpdated={() => void refresh()}
        />
      )}
      {!preview && (
        <BillingHistoryDialog
          open={historyOpen}
          onOpenChange={setHistoryOpen}
        />
      )}
    </>
  )
}
