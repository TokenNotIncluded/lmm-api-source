/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
export const storeApiRoot =
  import.meta.env.VITE_LMM_WEB_EDITION === 'ssmcp'
    ? '/api/ssmcp/store'
    : '/api/store'
