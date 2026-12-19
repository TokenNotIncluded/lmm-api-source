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
import { ArrowUpRight, History, Plus, RefreshCw } from 'lucide-react'
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { ConsoleDisclosure } from '@/components/layout/components/console-disclosure'
import { Button, buttonVariants } from '@/components/ui/button'
import { commerceScope, hasPending } from '@/features/commerce/native-client'
import { useAuthUserRefresh } from '@/features/onboarding'
import { ProfileCheckinCapability } from '@/features/profile/components/profile-feature-capabilities'
import { NativeWalletPromotions } from '@/features/promotions/native-wallet'
import { WALLET_PRODUCT_ID } from '@/features/store/wallet-product'
import { useSystemConfig } from '@/hooks/use-system-config'
import { cn } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth-store'

import { AffiliateRewardsCard } from './components/affiliate-rewards-card'
import { BillingHistoryDialog } from './components/dialogs/billing-history-dialog'
import { WalletOrderStatus } from './components/native-wallet-checkout'
import { WalletStatsCard } from './components/wallet-stats-card'
import { useCheckoutOwnerKey } from './hooks/use-checkout-scope'
import type { WalletPaymentReturn } from './lib/topup-link'
import { walletProjection } from './lib/wallet-projection'
import { WalletTransferDialog } from './transfers/sender-dialog'
import type { UserWalletData } from './types'

import './wallet-layout.css'

interface WalletProps {
  initialShowHistory?: boolean
  paymentReturn?: WalletPaymentReturn
  preview?: boolean
}

export function Wallet(props: WalletProps) {
  const ownerKey = useCheckoutOwnerKey()
  return <NativeWallet key={ownerKey} {...props} />
}

function NativeWallet({
  initialShowHistory = false,
  paymentReturn,
  preview = false,
}: WalletProps) {
  const { t } = useTranslation()
  useSystemConfig({ autoLoad: !preview })
  const account = useAuthStore((state) => state.auth.user)
  const user = preview ? null : (account as UserWalletData | null)
  const projection = walletProjection(user)
  const nativeCreditsAvailable =
    user?.financial_projection_available === true &&
    projection.available !== null
  const canUseWallet = nativeCreditsAvailable && Boolean(commerceScope())
  const purchaseHintId = useId()
  const { refreshUser } = useAuthUserRefresh()
  const [resumeCheckIn] = useState(() => {
    const scope = commerceScope()
    try {
      return !preview && !!scope && hasPending(scope, 'rewards')
    } catch {
      return !preview
    }
  })
  const [historyOpen, setHistoryOpen] = useState(initialShowHistory)
  const [transferOpen, setTransferOpen] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [refreshFailed, setRefreshFailed] = useState(false)
  const refresh = async () => {
    setRefreshing(true)
    setRefreshFailed(!(await refreshUser()))
    setRefreshing(false)
  }

  return (
    <>
      <SectionPageLayout>
        <SectionPageLayout.Title>{t('Wallet')}</SectionPageLayout.Title>
        <SectionPageLayout.Actions>
          <div className='flex min-w-0 flex-wrap items-center gap-2'>
            {!paymentReturn && (
              <Button
                variant='outline'
                className='min-h-11'
                aria-haspopup='dialog'
                disabled={preview}
                onClick={() => setHistoryOpen(true)}
              >
                <History className='size-4' aria-hidden='true' />
                {t('Order History')}
              </Button>
            )}
            <Button
              variant='ghost'
              size='icon'
              className='size-11'
              aria-label={t('Refresh account status')}
              title={t('Refresh account status')}
              aria-busy={refreshing}
              disabled={preview || refreshing}
              onClick={() => void refresh()}
            >
              <RefreshCw
                className={
                  refreshing ? 'size-4 motion-safe:animate-spin' : 'size-4'
                }
                aria-hidden='true'
              />
            </Button>
          </div>
        </SectionPageLayout.Actions>
        <SectionPageLayout.Content>
          <div className='wallet-page flex w-full flex-col gap-5 sm:gap-7'>
            {refreshFailed ? (
              <p className='text-destructive text-sm' role='alert'>
                {t('Refresh failed')}
              </p>
            ) : null}
            {paymentReturn && !preview ? (
              <WalletOrderStatus
                paymentReturn={paymentReturn}
                onOpenHistory={() => setHistoryOpen(true)}
                onUpdated={() => void refresh()}
              />
            ) : null}
            <WalletStatsCard
              user={user}
              balanceAction={
                <Button
                  variant='secondary'
                  aria-haspopup='dialog'
                  disabled={!canUseWallet}
                  onClick={() => setTransferOpen(true)}
                >
                  <ArrowUpRight aria-hidden='true' className='size-4' />
                  {t('Transfer')}
                </Button>
              }
              balanceTopup={
                canUseWallet && (
                  <div className='mt-4 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-2'>
                    <a
                      href={`/store/products/${WALLET_PRODUCT_ID}`}
                      aria-describedby={purchaseHintId}
                      className={cn(
                        buttonVariants(),
                        'h-auto min-h-11 max-w-full py-2.5 whitespace-normal'
                      )}
                    >
                      <Plus aria-hidden='true' />
                      {t('Purchase credits')}
                    </a>
                    <p
                      id={purchaseHintId}
                      className='text-muted-foreground min-w-0 flex-1 basis-44 text-sm'
                    >
                      {t(
                        'Choose an amount in the shop and review it before paying.'
                      )}
                    </p>
                  </div>
                )
              }
            />
            {nativeCreditsAvailable ? (
              paymentReturn ? null : (
                <WalletOrderStatus onUpdated={() => void refresh()} />
              )
            ) : (
              <p
                role='status'
                className='text-muted-foreground text-sm leading-6'
              >
                {t(
                  'Wallet data is unavailable. Payments and transfers are disabled until it is restored.'
                )}
              </p>
            )}
            <div className='wallet-rewards space-y-2 empty:hidden'>
              {user ? (
                <ConsoleDisclosure
                  id='wallet-rewards'
                  deferMount
                  defaultOpen={resumeCheckIn}
                  title={t('Check In')}
                >
                  <div className='space-y-3'>
                    <ProfileCheckinCapability
                      onUpdated={() => void refresh()}
                    />
                    {nativeCreditsAvailable ? (
                      <NativeWalletPromotions
                        onUpdated={() => void refresh()}
                      />
                    ) : null}
                  </div>
                </ConsoleDisclosure>
              ) : null}
              {user &&
              ((user.aff_quota ?? 0) > 0 || (user.aff_debt ?? 0) > 0) ? (
                <ConsoleDisclosure
                  id='available-rewards'
                  deferMount
                  title={t('Available Rewards')}
                >
                  <AffiliateRewardsCard user={user} />
                </ConsoleDisclosure>
              ) : null}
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
