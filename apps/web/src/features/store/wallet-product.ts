/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import type { i18n } from 'i18next'
import { useTranslation } from 'react-i18next'

import type { StoreProduct } from './types'

export const WALLET_PRODUCT_ID = 'wallet-topup'
export function isWalletProduct(
  product: Pick<StoreProduct, 'id' | 'record_kind'>
) {
  return (
    product.id === WALLET_PRODUCT_ID && product.record_kind === 'wallet_topup'
  )
}

const title = 'Wallet top-up'
const description =
  'Funds go to your current account. You cannot pay with your wallet balance.'
const amount = 'Choose amount'
export const walletProductTranslations = {
  en: { [title]: title, [description]: description, [amount]: amount },
  'zh-CN': {
    [title]: '站内余额充值',
    [description]: '充值金额将计入当前账户。仅支持外部支付，不能使用站内余额。',
    [amount]: '选择金额',
  },
  'zh-TW': {
    [title]: '站內餘額儲值',
    [description]:
      '儲值金額將存入目前的帳戶。僅支援外部付款，無法使用站內餘額。',
    [amount]: '選擇金額',
  },
  fr: {
    [title]: 'Recharger le portefeuille',
    [description]:
      'Votre compte actuel sera crédité. Vous ne pouvez pas payer avec le solde de votre portefeuille.',
    [amount]: 'Choisir le montant',
  },
  ja: {
    [title]: 'ウォレットにチャージ',
    [description]:
      '現在のアカウントに入金されます。ウォレット残高でのお支払いはできません。',
    [amount]: '金額を選択',
  },
  ru: {
    [title]: 'Пополнение кошелька',
    [description]:
      'Средства поступят на текущий аккаунт. Оплатить пополнение с баланса кошелька нельзя.',
    [amount]: 'Выбрать сумму',
  },
  vi: {
    [title]: 'Nạp tiền vào ví',
    [description]:
      'Tiền sẽ được cộng vào tài khoản hiện tại. Bạn không thể thanh toán bằng số dư ví.',
    [amount]: 'Chọn số tiền',
  },
} as const

const registered = new WeakSet<i18n>()
export function useWalletProductCopy() {
  const { t, i18n } = useTranslation()
  if (!registered.has(i18n)) {
    for (const [language, strings] of Object.entries(
      walletProductTranslations
    )) {
      i18n.addResourceBundle(language, 'translation', strings, true, false)
    }
    registered.add(i18n)
  }
  return { title: t(title), description: t(description), amount: t(amount) }
}
