/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
export type AuthScope = { userId: number; sessionId: string }
export type Money = { amount: number; unit: 'credits' }
export type FileRecord = { id: string; filename: string; content_type: string; size: number }
export type WorkflowStep =
  | { type: 'text'; text: string }
  | { type: 'file'; file_id: string }
  | { type: 'unique_stock' }
export type ProductRecord = {
  id: string
  owner_id: number
  title: string
  description: string
  kind: 'text' | 'file' | 'code' | 'workflow'
  price: Money
  payment_methods: string[]
  published: boolean
}
export type Product = ProductRecord & { available: number }
export type ProductInput = {
  id?: string
  title: string
  description: string
  price: Money
  payment_methods: string[]
  steps: WorkflowStep[]
  published: boolean
  request_key: string
}
export type Quote = {
  product_id: string
  quantity: number
  payment_method: string
  subtotal: Money
  total: Money
  fee: Money
  seller_net: Money
  quote_id: string
  expires_at: number
  provider_amount_minor?: number
  provider_currency?: string
}
export type OrderInput = {
  product_id: string
  quantity: number
  payment_method: string
  quote_id: string
  request_key: string
}
export type Order = {
  id: string
  product_id: string
  product_title: string
  seller_id: number
  buyer_id: number
  quantity: number
  total: Money
  fee_amount: number
  seller_amount: number
  payment_method: string
  state: 'pending_payment' | 'delivered_pending_settlement' | 'fulfilled' | 'rejected'
  method: 'provider' | 'free' | 'voucher'
}
export type Delivery = Order & {
  recipient?: string
  age_ciphertext?: string
  checkout_url?: string
  parts?: ({ type: 'text' | 'unique_stock'; text: string } | { type: 'file'; file: FileRecord })[]
}
export type Page<T> = { items: T[]; next?: string }
export type GitStoreConfig = {
  max_file_bytes: number
  workflow_steps: string[]
  payments_available: boolean
  payment_methods?: { id: string; label: string; kind: 'balance' | 'platform' | 'seller' }[]
}
export type VoucherBatch = {
  product_id: string
  quantity: number
  expires_at?: number
  vouchers: { id: string; code: string }[]
}
export type PendingRequest =
  | { kind: 'order'; request_key: string; order: OrderInput; quote: Quote }
  | { kind: 'redeem'; request_key: string }

export type MerchantPayment = {
  revision: number
  enabled: boolean
  merchant_id: string
  endpoint: string
  payment_type: 'alipay' | 'wxpay' | 'qqpay'
  currency: 'CNY'
  credits_per_minor: number
  max_order_credits: number
  key_configured: boolean
  fee_authorized: boolean
  fee_basis_points: number
  payment_method: 'seller_epay'
}
export type MerchantPaymentInput = Omit<MerchantPayment, 'revision' | 'key_configured' | 'fee_authorized' | 'fee_basis_points' | 'payment_method'> & {
  expected_revision: number
  secret_key?: string
  authorize_fee: boolean
  accepted_fee_basis_points?: number
}
