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
import { ChevronDown, Loader2, Search, X } from 'lucide-react'
import { useId, useState, type ComponentProps, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { DataTableViewOptions } from '@/components/data-table'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Drawer,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerFooter,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
} from '@/components/ui/drawer'
import { Input } from '@/components/ui/input'
import { useMediaQuery } from '@/hooks'
import type { RowData, Table } from '@/lib/table'
import { cn } from '@/lib/utils'

interface LogsFilterToolbarProps<TData extends RowData> {
  table: Table<TData>
  primaryFilters: ReactNode
  advancedFilters?: ReactNode
  mobilePinnedFilters?: ReactNode
  mobileFilters?: ReactNode
  mobileFilterCount?: number
  stats?: ReactNode
  showColumns?: boolean
  actionStart?: ReactNode
  hasActiveFilters: boolean
  hasAdvancedActiveFilters?: boolean
  advancedFilterCount?: number
  searchLoading?: boolean
  searchDisabled?: boolean
  validationMessage?: ReactNode
  onReset: () => void
  onSearch: () => void
  className?: string
}

interface LogsFilterFieldProps {
  children: ReactNode
  wide?: boolean
  className?: string
  label?: string
}

export function LogsFilterField(props: LogsFilterFieldProps) {
  return (
    <div
      className={cn(
        'min-w-0 [&_[data-slot=select-trigger]]:w-full [&_[data-slot=select-trigger]]:text-sm [&_[data-slot=select-value]]:leading-5',
        props.wide && '@min-[22rem]/primary:col-span-2',
        props.className
      )}
    >
      {props.label && (
        <div className='text-muted-foreground mb-1.5 text-xs'>
          {props.label}
        </div>
      )}
      {props.children}
    </div>
  )
}

export function LogsFilterInput(props: ComponentProps<typeof Input>) {
  return (
    <Input
      {...props}
      aria-label={props['aria-label'] ?? props.placeholder}
      className={cn(
        'h-11 min-w-0 text-base leading-5 sm:h-10 sm:text-sm',
        props.className
      )}
      onKeyDown={(event) => {
        if (event.key === 'Enter' && event.nativeEvent.isComposing) return
        props.onKeyDown?.(event)
      }}
    />
  )
}

export function LogsFilterToolbar<TData extends RowData>(
  props: LogsFilterToolbarProps<TData>
) {
  const { t } = useTranslation()
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const [mobileFiltersOpen, setMobileFiltersOpen] = useState(false)
  const [mobilePanelCollapsed, setMobilePanelCollapsed] = useState(false)
  const isMobile = useMediaQuery('(max-width: 640px)')

  const advancedPanelId = useId()
  const mobilePanelId = useId()
  const validationId = useId()
  const hasAdvancedFilters = props.advancedFilters != null
  const activeAdvancedCount =
    props.advancedFilterCount ?? (props.hasAdvancedActiveFilters ? 1 : 0)
  const activeMobileFilterCount = props.mobileFilterCount ?? activeAdvancedCount

  const handleMobileReset = () => {
    props.onReset()
    setMobileFiltersOpen(false)
  }

  const handleMobileSearch = () => {
    props.onSearch()
    setMobileFiltersOpen(false)
  }

  const advancedToggle = hasAdvancedFilters ? (
    <Button
      type='button'
      variant='ghost'
      onClick={() => setAdvancedOpen((open) => !open)}
      aria-expanded={advancedOpen}
      aria-controls={advancedPanelId}
      className={cn(
        'text-muted-foreground hover:text-foreground min-h-11 gap-1 px-2 sm:min-h-8',
        props.hasAdvancedActiveFilters &&
          !advancedOpen &&
          'text-primary hover:text-primary'
      )}
    >
      {advancedOpen ? t('Fewer filters') : t('More filters')}
      {activeAdvancedCount > 0 && (
        <Badge className='ml-0.5 size-5 justify-center p-0 text-[10px]'>
          {activeAdvancedCount}
        </Badge>
      )}
      <ChevronDown
        className={cn(
          'size-3.5 transition-transform duration-200',
          advancedOpen && 'rotate-180'
        )}
      />
    </Button>
  ) : null

  if (isMobile && props.mobilePinnedFilters != null) {
    return (
      <Drawer open={mobileFiltersOpen} onOpenChange={setMobileFiltersOpen}>
        <div
          className={cn(
            'console-log-toolbar min-w-0 space-y-3',
            props.className
          )}
        >
          {!mobileFiltersOpen && props.validationMessage && (
            <p
              id={validationId}
              role='alert'
              className='text-destructive text-xs'
            >
              {props.validationMessage}
            </p>
          )}
          <div
            id={mobilePanelId}
            hidden={mobilePanelCollapsed}
            style={{ display: mobilePanelCollapsed ? 'none' : undefined }}
            className='grid gap-2'
          >
            {props.mobilePinnedFilters}
          </div>

          <div
            className={cn(
              'flex flex-col gap-2',
              !mobilePanelCollapsed && 'mt-2'
            )}
          >
            {!mobilePanelCollapsed && props.stats}
            <div className='flex flex-wrap items-center justify-end gap-1 [&_button]:min-h-11 [&_button]:min-w-11'>
              <Button
                type='button'
                variant='ghost'
                size='icon'
                onClick={() =>
                  setMobilePanelCollapsed((collapsed) => !collapsed)
                }
                aria-expanded={!mobilePanelCollapsed}
                aria-controls={mobilePanelId}
                aria-label={mobilePanelCollapsed ? t('Expand') : t('Collapse')}
                className='text-muted-foreground hover:text-foreground mr-auto size-11'
              >
                <ChevronDown
                  className={cn(
                    'size-3.5 transition-transform duration-200',
                    !mobilePanelCollapsed && 'rotate-180'
                  )}
                />
              </Button>
              {props.actionStart}
              <DrawerTrigger
                render={
                  <Button
                    type='button'
                    variant='ghost'
                    className={cn(
                      'text-muted-foreground hover:text-foreground gap-1 px-2',
                      activeMobileFilterCount > 0 &&
                        'text-primary hover:text-primary'
                    )}
                  />
                }
              >
                {t('Filter')}
                {activeMobileFilterCount > 0 && (
                  <Badge className='ml-0.5 size-5 justify-center p-0 text-[10px]'>
                    {activeMobileFilterCount}
                  </Badge>
                )}
              </DrawerTrigger>
              <Button
                type='button'
                onClick={props.onSearch}
                className='px-2 @min-[28rem]/logs:px-4'
                title={t('Search')}
                aria-describedby={
                  props.validationMessage ? validationId : undefined
                }
                disabled={props.searchLoading || props.searchDisabled}
              >
                {props.searchLoading ? (
                  <Loader2 className='animate-spin' />
                ) : (
                  <Search
                    aria-hidden='true'
                    className='@min-[28rem]/logs:hidden'
                  />
                )}
                <span className='sr-only @min-[28rem]/logs:not-sr-only'>
                  {t('Search')}
                </span>
              </Button>
              {props.showColumns !== false && (
                <DataTableViewOptions table={props.table} />
              )}
            </div>
          </div>
        </div>

        <DrawerContent className='console-log-filter-drawer max-h-[85dvh] p-0'>
          <div className='mx-auto flex min-h-0 w-full max-w-md flex-1 flex-col overflow-hidden'>
            <DrawerHeader className='border-border/70 border-b px-4 py-3 text-left'>
              <div className='flex items-center justify-between gap-3'>
                <DrawerTitle>{t('Filter')}</DrawerTitle>
                <DrawerClose
                  render={
                    <Button
                      type='button'
                      variant='ghost'
                      size='icon'
                      className='size-11 shrink-0'
                      aria-label={t('Close')}
                    />
                  }
                >
                  <X aria-hidden='true' />
                </DrawerClose>
              </div>
              <DrawerDescription>
                {t('Adjust filters, then search to refresh the logs.')}
              </DrawerDescription>
            </DrawerHeader>
            <div className='flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto overscroll-contain px-4 py-4'>
              {props.mobileFilters ?? (
                <>
                  {props.primaryFilters}
                  {props.advancedFilters}
                </>
              )}
              {mobileFiltersOpen && props.validationMessage && (
                <p
                  id={validationId}
                  role='alert'
                  className='text-destructive text-xs'
                >
                  {props.validationMessage}
                </p>
              )}
            </div>
            <DrawerFooter className='border-border/70 grid grid-cols-2 gap-2 border-t px-4 py-3'>
              <Button
                type='button'
                variant='outline'
                onClick={handleMobileReset}
                disabled={!props.hasActiveFilters}
              >
                {t('Reset')}
              </Button>
              <Button
                type='button'
                onClick={handleMobileSearch}
                aria-describedby={
                  props.validationMessage ? validationId : undefined
                }
                disabled={props.searchLoading || props.searchDisabled}
              >
                {props.searchLoading && <Loader2 className='animate-spin' />}
                {t('Search')}
              </Button>
            </DrawerFooter>
          </div>
        </DrawerContent>
      </Drawer>
    )
  }

  return (
    <div
      className={cn('console-log-toolbar min-w-0 space-y-4', props.className)}
    >
      <div className='flex flex-wrap items-end gap-3'>
        <div className='@container/primary min-w-0 flex-[1_1_23rem]'>
          <div className='grid grid-cols-1 items-end gap-3 @min-[22rem]/primary:grid-cols-2 @min-[44rem]/primary:grid-cols-4'>
            {props.primaryFilters}
          </div>
        </div>
        {advancedToggle && (
          <div className='flex shrink-0 items-center justify-end'>
            {advancedToggle}
          </div>
        )}
      </div>

      {props.advancedFilters != null && (
        <div
          id={advancedPanelId}
          hidden={!advancedOpen}
          style={{ display: advancedOpen ? undefined : 'none' }}
          className='bg-card grid max-h-[min(26rem,42dvh)] grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] items-start gap-4 overflow-y-auto rounded-xl p-4'
        >
          {props.advancedFilters}
        </div>
      )}

      {props.validationMessage && (
        <p id={validationId} role='alert' className='text-destructive text-xs'>
          {props.validationMessage}
        </p>
      )}
      <div className='flex flex-wrap items-center gap-2'>
        {props.stats}
        <div className='ms-auto flex flex-wrap items-center justify-end gap-1.5 sm:gap-2 [&_button]:max-sm:min-h-11'>
          {props.actionStart}
          <Button
            type='button'
            variant='outline'
            onClick={props.onReset}
            disabled={!props.hasActiveFilters}
          >
            {t('Reset')}
          </Button>
          <Button
            type='button'
            onClick={props.onSearch}
            aria-describedby={
              props.validationMessage ? validationId : undefined
            }
            disabled={props.searchLoading || props.searchDisabled}
          >
            {props.searchLoading && <Loader2 className='animate-spin' />}
            {t('Search')}
          </Button>
          {props.showColumns !== false && (
            <DataTableViewOptions table={props.table} />
          )}
        </div>
      </div>
    </div>
  )
}
