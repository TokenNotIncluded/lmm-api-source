/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/

import { useTranslation } from 'react-i18next'

import {
  nativeCreditDisplay,
  walletProjection,
} from '@/features/wallet/lib/wallet-projection'
import { walletReferenceValue } from '@/features/wallet/lib/wallet-reference'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import { toIntlLocale } from '@/i18n/languages'
import { useAuthStore } from '@/stores/auth-store'

/** Every console balance uses the same Core projection, including unknowns. */
export function useAccountBalance() {
  const { t, i18n } = useTranslation()
  const { config, currency } = useWalletCurrency()
  const user = useAuthStore((state) => state.auth.user)
  const { available } = walletProjection(user)
  const balance = nativeCreditDisplay(available, t('Credits'), t('Unknown'))
  const reference = walletReferenceValue(
    available,
    currency,
    config,
    toIntlLocale(i18n.resolvedLanguage || i18n.language)
  )
  const balanceLabel = reference ? t('Reference value') : t('Balance')
  const description = reference
    ? `${balanceLabel}: ${reference} · ${t('Balance')}: ${balance}`
    : `${balanceLabel}: ${balance}`

  return {
    balance,
    balanceLabel,
    currency,
    description,
    reference,
    visibleBalance: reference ? `≈ ${reference}` : balance,
    walletAction: t('Wallet'),
  }
}
