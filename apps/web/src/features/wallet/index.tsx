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
import { History, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { ConsoleDisclosure } from '@/components/layout/components/console-disclosure'
import { Button } from '@/components/ui/button'
import { commerceScope, hasPending } from '@/features/commerce/native-client'
import { useAuthUserRefresh } from '@/features/onboarding'
import { ProfileCheckinCapability } from '@/features/profile/components/profile-feature-capabilities'
import { NativeWalletPromotions } from '@/features/promotions/native-wallet'
import { useSystemConfig } from '@/hooks/use-system-config'
import { useAuthStore } from '@/stores/auth-store'

import { AffiliateRewardsCard } from './components/affiliate-rewards-card'
import { BillingHistoryDialog } from './components/dialogs/billing-history-dialog'
import { NativeWalletCheckout } from './components/native-wallet-checkout'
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

function NativeWallet({
  initialShowHistory = false,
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
        <SectionPageLayout.Title>
          <span className='whitespace-nowrap'>{t('Wallet')}</span>
        </SectionPageLayout.Title>
        <SectionPageLayout.Actions>
          <div className='flex flex-wrap items-center justify-end gap-1'>
            <Button
              variant='outline'
              className='min-h-11'
              disabled={preview}
              onClick={() => setHistoryOpen(true)}
            >
              <History className='size-4' aria-hidden='true' />
              {t('Order History')}
            </Button>
            <Button
              variant='ghost'
              size='icon'
              className='size-11'
              aria-label={t('Refresh account status')}
              title={t('Refresh account status')}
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
                    <h2 className='text-base font-semibold tracking-tight'>
                      {t('Add funds')}
                    </h2>
                    <p className='text-muted-foreground text-sm leading-7'>
                      {t(
                        'Wallet data is unavailable. Payments and transfers are disabled until it is restored.'
                      )}
                    </p>
                    <div className='mt-auto flex flex-wrap gap-2'>
                      <Button disabled>{t('Add funds')}</Button>
                    </div>
                  </section>
                )}
              </div>
            </div>
            <div className='space-y-3'>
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
