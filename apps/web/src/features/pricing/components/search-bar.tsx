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
import { Search, X } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

export interface SearchBarProps {
  value: string
  onChange: (value: string) => void
  onClear: () => void
  placeholder?: string
  className?: string
}

export function SearchBar(props: SearchBarProps) {
  const { t } = useTranslation()
  const inputRef = useRef<HTMLInputElement>(null)
  const commandKey =
    typeof navigator !== 'undefined' &&
    /Mac|iPhone|iPad/.test(navigator.platform)

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (e.defaultPrevented || e.isComposing) return
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        inputRef.current?.focus()
      }
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [])

  return (
    <div className={cn('relative', props.className)}>
      <Search
        className='text-muted-foreground pointer-events-none absolute top-1/2 left-3.5 size-4 -translate-y-1/2'
        aria-hidden='true'
      />
      <input
        ref={inputRef}
        type='text'
        inputMode='search'
        enterKeyHint='search'
        autoComplete='off'
        autoCapitalize='none'
        spellCheck={false}
        aria-keyshortcuts='Control+k Meta+k'
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === 'Enter') {
            event.currentTarget.blur()
            return
          }
          if (event.key !== 'Escape') return
          if (props.value) props.onClear()
          else event.currentTarget.blur()
        }}
        placeholder={props.placeholder || t('Search models...')}
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
        className={cn(
          'border-transparent bg-card placeholder:text-muted-foreground',
          'hover:bg-muted/65 focus:bg-background',
          'focus:border-primary/50 focus:ring-primary/20 focus:ring-2',
          'h-11 w-full rounded-lg border pl-10 text-base transition-colors outline-none sm:h-10 sm:text-sm motion-reduce:transition-none',
          props.value ? 'pr-12 sm:pr-10' : 'pr-3 sm:pr-16'
        )}
        aria-label={t('Search models')}
      />
      <div className='absolute top-1/2 right-0 flex -translate-y-1/2 items-center gap-1 sm:right-2'>
        {props.value ? (
          <Button
            variant='ghost'
            size='icon'
            onClick={() => {
              props.onClear()
              inputRef.current?.focus()
            }}
            className='text-muted-foreground hover:text-foreground size-11 sm:size-7'
            aria-label={t('Clear search')}
          >
            <X className='size-4' />
          </Button>
        ) : (
          <kbd className='text-muted-foreground bg-background pointer-events-none hidden rounded-md px-2 py-1 font-mono text-[11px] sm:inline-block'>
            {commandKey ? '⌘ K' : 'Ctrl K'}
          </kbd>
        )}
      </div>
    </div>
  )
}
