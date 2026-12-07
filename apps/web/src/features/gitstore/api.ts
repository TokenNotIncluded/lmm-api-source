/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { api, type ApiRequestConfig } from '@/lib/api'

import type { AuthScope, Delivery, FileRecord, GitStoreConfig, Order, OrderInput, Page, Product, ProductRecord, ProductInput, Quote, VoucherBatch, MerchantPayment, MerchantPaymentInput } from './types'

const root = '/api/gitstore'
type Envelope<T> = { success: boolean; data?: T; message?: string }
export class GitStoreError extends Error {
  constructor(readonly status?: number, readonly code?: string) {
    super('The request could not be completed. Your input is preserved.')
    this.name = 'GitStoreError'
  }
}
function options(scope: AuthScope, write = false): ApiRequestConfig {
  return {
    authScope: scope,
    skipAuthRefresh: write,
    skipBusinessError: true,
    skipErrorHandler: true,
    disableDuplicate: true,
    timeout: 20_000,
  }
}
async function request<T>(scope: AuthScope, method: 'get' | 'post' | 'put', path: string, data?: unknown, config: ApiRequestConfig = {}): Promise<T> {
  try {
    const response = await api.request<Envelope<T>>({
      ...options(scope, method !== 'get'), ...config, method, url: path.startsWith('/api/') ? path : root + path, data,
    })
    if (response.data?.success !== true || response.data.data === undefined) {
      throw new GitStoreError(response.status, response.data?.message)
    }
    return response.data.data
  } catch (error) {
    if (error instanceof GitStoreError) throw error
    const response = (error as { response?: { status: number; data?: { message?: string } } }).response
    throw new GitStoreError(response?.status, response?.data?.message)
  }
}
const id = encodeURIComponent
export const gitStoreApi = {
  merchantPayment: (scope: AuthScope) => request<MerchantPayment>(scope, 'get', '/api/git-store/merchant/payment'),
  saveMerchantPayment: (scope: AuthScope, input: MerchantPaymentInput) => request<MerchantPayment>(scope, 'put', '/api/git-store/merchant/payment', input),
  config: (scope: AuthScope, sellerId?: number) => request<GitStoreConfig>(scope, 'get', '/config', undefined, { params: sellerId ? { seller_id: sellerId } : {} }),
  products: (scope: AuthScope, own = false, after = '') => request<Page<Product>>(scope, 'get', '/products', undefined, { params: { own, after, limit: 50 } }),
  saveProduct: (scope: AuthScope, input: ProductInput) => request<ProductRecord>(scope, 'post', '/products', input),
  upload: (scope: AuthScope, file: File, key: string) => request<FileRecord>(scope, 'post', '/files', file, {
    params: { filename: file.name, content_type: file.type || 'application/octet-stream' },
    headers: { 'Content-Type': file.type || 'application/octet-stream', 'Idempotency-Key': key },
    timeout: 60_000,
  }),
  stock: (scope: AuthScope, productId: string, items: string[], key: string) => request<unknown>(scope, 'post', `/products/${id(productId)}/stock`, { items, request_key: key }),
  issue: (scope: AuthScope, productId: string, count: number, key: string) => request<VoucherBatch>(scope, 'post', `/products/${id(productId)}/vouchers`, { quantity: 1, count, request_key: key }),
  quote: (scope: AuthScope, productId: string, quantity: number, paymentMethod: string) => request<Quote>(scope, 'get', `/products/${id(productId)}/quote`, undefined, { params: { quantity, payment_method: paymentMethod } }),
  order: (scope: AuthScope, input: OrderInput) => request<Delivery>(scope, 'post', '/orders', input),
  redeem: (scope: AuthScope, code: string, key: string) => request<Delivery>(scope, 'post', '/redeem', { code, request_key: key }),
  orders: (scope: AuthScope, after = '') => request<Page<Order>>(scope, 'get', '/orders', undefined, { params: { after, limit: 50 } }),
  delivery: (scope: AuthScope, orderId: string) => request<Delivery>(scope, 'get', `/orders/${id(orderId)}`),
  lookup: (scope: AuthScope, kind: 'order' | 'redeem', key: string) => request<Delivery>(scope, 'get', '/orders/lookup', undefined, { params: { kind, request_key: key } }),
  resume: (scope: AuthScope, orderId: string) => request<Delivery>(scope, 'post', `/orders/${id(orderId)}/retry`, {}),
  download: async (scope: AuthScope, orderId: string, file: FileRecord) => {
    const response = await api.get<Blob>(`${root}/orders/${id(orderId)}/files/${id(file.id)}`, {
      ...options(scope), responseType: 'blob', timeout: 60_000,
    })
    const url = URL.createObjectURL(response.data)
    const anchor = document.createElement('a')
    anchor.href = url
    anchor.download = file.filename.replace(/[\\/\u0000-\u001f]/g, '_') || 'download'
    anchor.rel = 'noopener'
    anchor.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
  },
}

export function isDefiniteFailure(error: unknown) {
  return error instanceof GitStoreError && [400, 401, 403, 404, 409, 413, 422].includes(error.status ?? 0)
}
