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
/**
 * Fallback copy method using document.execCommand (works in HTTP)
 */
function fallbackCopyToClipboard(text: string): boolean {
  const previousFocus = document.activeElement
  const selection = window.getSelection()
  const previousRanges = selection
    ? Array.from({ length: selection.rangeCount }, (_, index) =>
        selection.getRangeAt(index).cloneRange()
      )
    : []
  const textArea = document.createElement('textarea')
  textArea.value = text
  textArea.style.position = 'fixed'
  textArea.style.left = '-999999px'
  textArea.style.top = '-999999px'
  textArea.style.opacity = '0'
  textArea.setAttribute('readonly', '')

  try {
    document.body.appendChild(textArea)
    textArea.focus({ preventScroll: true })
    textArea.select()

    // Retain the selection path used by iOS clipboard implementations.
    const range = document.createRange()
    range.selectNodeContents(textArea)
    if (selection) {
      selection.removeAllRanges()
      selection.addRange(range)
    }
    textArea.setSelectionRange(0, text.length)

    return document.execCommand('copy')
  } catch {
    return false
  } finally {
    textArea.remove()
    if (
      previousFocus instanceof HTMLElement &&
      previousFocus.isConnected &&
      !previousFocus.matches(':disabled') &&
      !previousFocus.closest('[inert]')
    ) {
      previousFocus.focus({ preventScroll: true })
    }
    if (selection) {
      selection.removeAllRanges()
      for (const range of previousRanges) {
        if (
          range.startContainer.isConnected &&
          range.endContainer.isConnected
        ) {
          selection.addRange(range)
        }
      }
    }
  }
}

/**
 * Copy text to clipboard with fallback support for HTTP environments
 *
 * @param text - The text to copy
 * @returns Promise that resolves to true if successful, false otherwise
 *
 * @example
 * ```ts
 * const success = await copyToClipboard('Hello, World!')
 * if (success) {
 *   console.log('Copied successfully')
 * }
 * ```
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  // Guard for SSR / non-browser environments
  if (typeof window === 'undefined' || typeof document === 'undefined') {
    return false
  }

  // Try modern clipboard API first (HTTPS required)
  if (navigator?.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Clipboard permissions may require the synchronous fallback.
      return fallbackCopyToClipboard(text)
    }
  } else {
    // Use fallback method directly
    return fallbackCopyToClipboard(text)
  }
}
