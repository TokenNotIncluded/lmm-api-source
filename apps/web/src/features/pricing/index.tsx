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
import { Link } from '@tanstack/react-router'
import { Store } from 'lucide-react'
import { lazy, Suspense, useCallback, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { ForgePublicShell } from '@/features/forge/forge-public-shell'
import { usePurchaseEntry } from '@/features/forge/use-purchase-entry'
import { cn } from '@/lib/utils'

import {
  EmptyState,
  LoadingSkeleton,
  PricingTable,
  PricingToolbar,
  SearchBar,
  ModelDetailsDrawer,
  VendorIconWall,
  VendorModelSections,
} from './components'
import { ModelCompareTray } from './components/model-compare-tray'
import { EXCLUDED_GROUPS, SORT_OPTIONS, VIEW_MODES } from './constants'
import { useFilters } from './hooks/use-filters'
import { usePerfMap } from './hooks/use-perf-map'
import { usePricingData } from './hooks/use-pricing-data'
import { MAX_COMPARE_MODELS, toggleCompareSelection } from './lib/model-compare'

/** Models revealed per "Load more" click on the vendor grid. */
const PAGE_SIZE = 48

const LazyModelCompareDialog = lazy(() =>
  import('./components/model-compare-dialog').then((m) => ({
    default: m.ModelCompareDialog,
  }))
)

/** A searchable model catalog, grouped by vendor for price comparison. */
export function Pricing() {
  const { t } = useTranslation()
  const entry = usePurchaseEntry()
  const [selectedModelName, setSelectedModelName] = useState<string | null>(
    null
  )
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE)
  const [compareNames, setCompareNames] = useState<string[]>([])
  const [compareOpen, setCompareOpen] = useState(false)

  const {
    models,
    vendors,
    groupRatio,
    usableGroup,
    endpointMap,
    autoGroups,
    catalogAvailable,
    catalogVisibility,
    emptyReason,
    publicViewAvailable,
    isPublicView,
    viewPublicCatalog,
    viewAccountCatalog,
    isLoading,
    error,
    refetch,
    displayCurrency,
    setDisplayCurrency,
    displayCurrencyError,
    performanceAvailable,
  } = usePricingData()

  const {
    searchInput,
    sortBy,
    vendorFilter,
    groupFilter,
    quotaTypeFilter,
    endpointTypeFilter,
    tagFilter,
    tokenUnit,
    viewMode,
    setSearchInput,
    setSortBy,
    setVendorFilter,
    setGroupFilter,
    setQuotaTypeFilter,
    setEndpointTypeFilter,
    setTagFilter,
    setTokenUnit,
    setViewMode,
    filteredModels,
    vendorModels,
    hasActiveFilters,
    activeFilterCount,
    availableTags,
    clearFilters,
    clearSearch,
  } = useFilters(models || [])

  const { perfMap } = usePerfMap({ enabled: performanceAvailable })

  const handleModelClick = useCallback((modelName: string) => {
    setSelectedModelName(modelName)
  }, [])

  const selectedModel = useMemo(
    () =>
      selectedModelName
        ? (models || []).find(
            (model) => model.model_name === selectedModelName
          ) || null
        : null,
    [models, selectedModelName]
  )

  const handleToggleCompare = useCallback((modelName: string) => {
    setCompareNames((current) => toggleCompareSelection(current, modelName))
  }, [])

  const compareModels = useMemo(() => {
    const byName = new Map(
      (models || []).map((model) => [model.model_name, model])
    )
    return compareNames.flatMap((name) => byName.get(name) ?? [])
  }, [compareNames, models])

  const availableGroups = useMemo(
    () =>
      Object.keys(usableGroup || {}).filter(
        (g) => !EXCLUDED_GROUPS.includes(g)
      ),
    [usableGroup]
  )

  const handleClearAll = useCallback(() => {
    clearFilters({ includeSearch: true })
    setVisibleCount(PAGE_SIZE)
  }, [clearFilters])

  // Reveal the filtered catalog progressively without unmounting earlier rows.
  const visibleModels = useMemo(
    () => filteredModels.slice(0, visibleCount),
    [filteredModels, visibleCount]
  )
  const hasMore = filteredModels.length > visibleModels.length

  const renderPricingContent = () => {
    if (filteredModels.length === 0) {
      return (
        <EmptyState
          searchQuery={searchInput}
          hasActiveFilters={hasActiveFilters}
          onClearFilters={handleClearAll}
          emptyReason={emptyReason}
          onViewPublic={
            publicViewAvailable
              ? () => {
                  handleClearAll()
                  viewPublicCatalog()
                }
              : undefined
          }
          error={error}
          onRetry={refetch}
        />
      )
    }

    if (viewMode === VIEW_MODES.CARD) {
      return (
        <>
          <VendorModelSections
            models={visibleModels}
            groupByVendor={sortBy === SORT_OPTIONS.NAME}
            onModelClick={handleModelClick}
            tokenUnit={tokenUnit}
            displayCurrency={displayCurrency}
            selectedGroup={groupFilter}
            perfMap={perfMap}
            compareSelection={compareNames}
            compareFull={compareNames.length >= MAX_COMPARE_MODELS}
            onToggleCompare={handleToggleCompare}
          />
          {hasMore ? (
            <div className='mt-10 flex justify-center'>
              <button
                type='button'
                onClick={() => setVisibleCount((count) => count + PAGE_SIZE)}
                className='bg-muted/60 hover:bg-muted focus-visible:ring-ring/50 h-11 rounded-lg px-8 text-sm font-medium transition-colors outline-none focus-visible:ring-2 motion-reduce:transition-none'
              >
                {t('Load more')}
              </button>
            </div>
          ) : null}
        </>
      )
    }

    return (
      <PricingTable
        models={filteredModels}
        tokenUnit={tokenUnit}
        displayCurrency={displayCurrency}
        selectedGroup={groupFilter}
        perfMap={perfMap}
        onModelClick={handleModelClick}
      />
    )
  }

  if (isLoading || (!catalogAvailable && !error)) {
    return (
      <ForgePublicShell>
        <div className='min-h-svh'>
          <div className='mx-auto w-full max-w-7xl px-5 py-8 md:px-10'>
            <LoadingSkeleton viewMode={viewMode} />
          </div>
        </div>
      </ForgePublicShell>
    )
  }

  return (
    <ForgePublicShell>
      <div className='min-h-svh'>
        <div
          className={cn(
            'mx-auto w-full max-w-7xl px-5 md:px-10',
            compareModels.length > 0 ? 'pb-32' : 'pb-20'
          )}
        >
          <div className='pt-6 pb-2 sm:pt-10 sm:pb-3'>
            <div className='flex flex-wrap items-center justify-between gap-3 sm:gap-6'>
              <div className='min-w-0'>
                <h1 className='text-2xl leading-tight font-semibold tracking-tight text-balance sm:text-4xl'>
                  {t('Models and pricing')}
                </h1>
              </div>
              <Button
                size='lg'
                className='h-auto min-h-11 max-w-full px-4 py-2.5 text-sm whitespace-normal sm:px-5'
                render={
                  <Link
                    to={entry.to}
                    search={
                      entry.to === '/sign-in'
                        ? { redirect: '/store' }
                        : undefined
                    }
                  />
                }
              >
                {entry.to === '/store' && (
                  <Store className='size-4' aria-hidden='true' />
                )}
                {t(entry.label)}
              </Button>
            </div>
          </div>

          {(catalogVisibility === 'public' || isPublicView) && (
            <div className='mb-1 flex flex-wrap items-center justify-between gap-3'>
              <p className='text-muted-foreground max-w-2xl text-[13px] leading-relaxed sm:text-sm'>
                {t(
                  'Public catalog prices do not grant permission to use a model.'
                )}
              </p>
              {isPublicView ? (
                <Button
                  type='button'
                  variant='outline'
                  onClick={viewAccountCatalog}
                >
                  {t('Back to my catalog')}
                </Button>
              ) : null}
            </div>
          )}

          {catalogAvailable && (
            <>
              <PricingToolbar
                search={
                  <SearchBar
                    value={searchInput}
                    onChange={setSearchInput}
                    onClear={clearSearch}
                    placeholder={t('Search models')}
                    className='min-w-0 flex-1'
                  />
                }
                filteredCount={filteredModels.length}
                totalCount={models?.length}
                sortBy={sortBy}
                onSortChange={setSortBy}
                tokenUnit={tokenUnit}
                onTokenUnitChange={setTokenUnit}
                displayCurrency={displayCurrency}
                onDisplayCurrencyChange={(currency) => {
                  void setDisplayCurrency(currency)
                }}
                viewMode={viewMode}
                onViewModeChange={(next) => {
                  setViewMode(next)
                  setVisibleCount(PAGE_SIZE)
                }}
                quotaTypeFilter={quotaTypeFilter}
                endpointTypeFilter={endpointTypeFilter}
                vendorFilter={vendorFilter}
                groupFilter={groupFilter}
                tagFilter={tagFilter}
                onQuotaTypeChange={setQuotaTypeFilter}
                onEndpointTypeChange={setEndpointTypeFilter}
                onVendorChange={setVendorFilter}
                onGroupChange={setGroupFilter}
                onTagChange={setTagFilter}
                vendors={vendors || []}
                vendorModels={vendorModels}
                groups={availableGroups}
                groupRatios={groupRatio}
                tags={availableTags}
                models={models || []}
                hasActiveFilters={hasActiveFilters}
                activeFilterCount={activeFilterCount}
                onClearFilters={() => {
                  clearFilters()
                  setVisibleCount(PAGE_SIZE)
                }}
              />
              {displayCurrencyError && (
                <p role='alert' className='text-destructive mb-3 text-xs'>
                  {t(displayCurrencyError)}
                </p>
              )}

              <VendorIconWall
                vendors={vendors || []}
                models={vendorModels}
                activeVendor={vendorFilter}
                onVendorChange={(next) => {
                  setVendorFilter(next)
                  setVisibleCount(PAGE_SIZE)
                }}
              />
            </>
          )}

          <main className='min-w-0'>{renderPricingContent()}</main>
        </div>

        {selectedModel && (
          <ModelDetailsDrawer
            open={Boolean(selectedModel)}
            onOpenChange={(open) => {
              if (!open) setSelectedModelName(null)
            }}
            model={selectedModel}
            groupRatio={groupRatio || {}}
            usableGroup={usableGroup || {}}
            endpointMap={endpointMap}
            autoGroups={autoGroups || []}
            tokenUnit={tokenUnit}
            displayCurrency={displayCurrency}
          />
        )}

        {!compareOpen && !selectedModel && (
          <ModelCompareTray
            models={compareModels}
            onRemove={handleToggleCompare}
            onClear={() => setCompareNames([])}
            onCompare={() => setCompareOpen(true)}
          />
        )}
        {compareOpen && compareModels.length >= 2 && (
          <Suspense fallback={null}>
            <LazyModelCompareDialog
              open
              onOpenChange={setCompareOpen}
              models={compareModels}
              tokenUnit={tokenUnit}
              displayCurrency={displayCurrency}
              selectedGroup={groupFilter}
              perfMap={perfMap}
              onRemove={handleToggleCompare}
              onViewDetails={(modelName) => {
                setCompareOpen(false)
                setSelectedModelName(modelName)
              }}
            />
          </Suspense>
        )}
      </div>
    </ForgePublicShell>
  )
}
