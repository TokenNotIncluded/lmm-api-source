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
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  DataTablePagination,
  DataTableRow,
  DataTableView,
  useDataTable,
} from '@/components/data-table'
import type { Row, PaginationState } from '@/lib/table'

import { DEFAULT_PRICING_PAGE_SIZE, DEFAULT_TOKEN_UNIT } from '../constants'
import type { ModelPerfBadgeData } from '../lib/model-perf'
import type { PricingModel, TokenUnit, PriceDisplayCurrency } from '../types'
import { usePricingColumns } from './pricing-columns'

import '../pricing-editorial.css'

export interface PricingTableProps {
  models: PricingModel[]
  isLoading?: boolean
  tokenUnit?: TokenUnit
  displayCurrency?: PriceDisplayCurrency
  selectedGroup?: string
  perfMap?: ReadonlyMap<string, ModelPerfBadgeData>
  onModelClick?: (modelName: string) => void
}

export function PricingTable(props: PricingTableProps) {
  const { t } = useTranslation()
  const {
    models,
    isLoading = false,
    tokenUnit = DEFAULT_TOKEN_UNIT,
    displayCurrency = 'USD',
    selectedGroup,
    perfMap,
    onModelClick,
  } = props

  const [pagination, setPagination] = useState<PaginationState>({
    pageIndex: 0,
    pageSize: DEFAULT_PRICING_PAGE_SIZE,
  })

  const columns = usePricingColumns({
    tokenUnit,
    displayCurrency,
    selectedGroup,
    perfMap,
    onModelClick,
  })

  const { table } = useDataTable({
    data: models,
    columns,
    pageCount: Math.ceil(models.length / pagination.pageSize),
    pagination,
    onPaginationChange: setPagination,
    manualPagination: false,
    withFilteredRowModel: false,
    // Price and name ordering belong to the URL-backed catalog toolbar.
    enableSorting: false,
    withSortedRowModel: false,
    withFacetedRowModel: false,
  })

  return (
    <div className='pricing-table space-y-5'>
      <DataTableView
        table={table}
        containerClassName='rounded-none border-x-0 border-t-0 shadow-none'
        isLoading={isLoading}
        emptyTitle={t('No Models Found')}
        emptyDescription={t('No models match your current filters.')}
        skeletonKeyPrefix='pricing-skeleton'
        applyHeaderSize
        getColumnClassName={(_columnId, kind) =>
          kind === 'header' ? 'text-muted-foreground font-medium' : undefined
        }
        renderRow={(row: Row<PricingModel>) => (
          <DataTableRow
            key={row.id}
            row={row}
            className={onModelClick ? 'cursor-pointer' : undefined}
            onClick={() => onModelClick?.(row.original.model_name)}
          />
        )}
      />

      {!isLoading && models.length > 0 && <DataTablePagination table={table} />}
    </div>
  )
}
