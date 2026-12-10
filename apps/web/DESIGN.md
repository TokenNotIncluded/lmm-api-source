---
name: 'LMM Forge Console'
colors:
  background: 'var(--background)'
  surface: 'var(--card)'
  text: 'var(--foreground)'
  primary: 'var(--primary)'
---

# Design System: LMM Forge Console

## Visual Theme & Atmosphere

- [observed] Authenticated product surfaces use a restrained, Google-inspired console with open spacing, neutral tonal surfaces, semantic accents, and theme-aware navigation. Classic is the default palette: white and pale-gray surfaces with a blue primary action in light mode. Ant remains an optional warm paper/clay palette with warm charcoal in dark mode. Existing saved palette and font choices are preserved. Shared page cards have no decorative border or shadow.
- [observed] Authentication uses the active semantic palette and a centered, single-column form. Public scenes retain their declared visual exceptions; their editorial palettes do not become defaults for operational pages.
- [design rule] Make the current task easy to scan through alignment, typography, and space. Give related controls one clear group; let secondary history and metadata recede without surrounding each region with a frame.

## Color Palette & Roles

- [observed] Components consume semantic variables: `--background`, `--foreground`, `--card`, `--muted`, `--primary`, `--border`, `--success`, `--warning`, `--info`, `--destructive`, and their foreground pairs.
- [observed] Both light and dark modes define complete semantic roles. State is never encoded by a literal page-local color alone.
- [observed] The optional Ant palette defines its canvas, surfaces and clay accent in `theme-presets.css`. Default Classic canvas/card pairs are `#ffffff` / `#f7f8fa` in light mode and `#111214` / `#1b1d21` in dark mode. Components consume semantic variables so palette and user preferences remain effective.
- [observed] Forge raw identity tokens use warm paper/ink, cactus, clay, and sage values, but they are mapped through shared theme variables before components consume them.
- [inferred confidence=high] Third-party providers do not introduce their own palette. Use a provider mark only when an approved shared identity token already exists.

## Typography Rules

- [observed] The default Classic preset resolves the automatic font choice to Public Sans through `--font-body`. Ant resolves it to Lora; other presets also use Public Sans. An explicit font preference overrides the preset. Utility screens using `--font-sans` retain Public Sans.
- [observed] Console page titles use `clamp(1.5rem, 2.5cqi, 2rem)`, weight 600, a 1.25 line height and tight tracking. Their scale follows the available content container, and long titles can wrap. Shared card titles use medium weight; page and section headings have no decorative cut marker.
- [inferred confidence=high] Let a clear title and readable text measure lead the page. Use tabular numerals for comparable values and generous gaps between sections; reserve display/serif treatments for established editorial scenes and explicit typography preferences.

## Component Stylings

- [observed] shadcn/ui is configured as `base-luma`, neutral, CSS-variable driven, with Hugeicons and an inverted subtle menu.
- [observed] Existing primitives carry hover, focus, disabled, error, loading, light/dark, and reduced-motion behavior. Prefer them over page-local replacements.
- [observed] `Card` defaults to the `paper` variant: a tonal surface with no border, ring or shadow. Shared card padding is 20px on compact screens and 28px from `sm`; small cards retain 16px padding. The explicit `outlined` variant remains available where a boundary serves the interaction.
- [observed] Settings forms use a two-column desktop grid, full-span switch/textarea rows, shared-radius grouped controls, and a consistent vertical rhythm.
- [observed] Error states combine a named icon, title, optional description, and an explicit retry/action; toast is not the only recovery path.
- [inferred confidence=high] Cards represent true grouped tools or independently actionable objects, not every row or section. Badges represent state/count only; filters use controls with real selection semantics.

### Component foundation

Luma recipes are applied to the owned primitive source files on the Base UI version pinned in [package.json](package.json). Preserve existing exports, custom sizing, semantic colors, keyboard behavior, menu event adapters and page-level class overrides. `src/components/ui/luma-migration.json` records the component inventory and upstream CSS checksum; `src/components/ui/LUMA-LICENSE.txt` preserves source attribution.

Drawer composes Base UI Portal, Backdrop, Viewport, Popup, Content and VirtualKeyboardProvider. Its trigger uses `render` instead of `asChild`. OTP renders actual Base UI inputs; its authentication consumer maps React Hook Form's value/onChange/ref, keeps numeric validation and backup-code mode, and sets `autoSubmit={false}`. OTPField is project-specific rather than the Luma registry's input-otp recipe. `vaul` and `input-otp` are not direct runtime dependencies.

TanStack Table, React Hook Form, cmdk, Sonner and React Day Picker retain their own roles. Primitive updates do not replace charts, the editor, brand icons, the token cloud or every business layout. Preserve 44px native selects on phones, controlled multiline height, paper cards, line/vertical tabs and reduced-motion support. Component changes must preserve access permissions, payment, price locks and login endpoint behavior.

### Component review

Run from `apps/web`:

```sh
LMM_ENABLE_PERSONA_DEBUG=1 bun run dev --port 4174
node scripts/ui-foundation-review.mjs
```

The loopback-only `/?ui_review=1` component gallery uses a separate debug entry and is not imported by production routes. The review script exercises tabs/drafts, switch geometry, OTP paste/validation/explicit submission, nested dialog select, drawer input/Escape/focus restoration and reduced motion at 1440, 834, 390 and 320 pixels. Set `CONSOLE_REVIEW_OUTPUT` for artifacts; `PLAYWRIGHT_MODULE` may point to an installed Playwright module.

Choose the console page, interaction or navigation script for the changed behavior, following the [working guide](../../docs/agent-workflows.md#按范围选择检查). The gallery blocks external/API traffic and uses synthetic local data. It does not sign in to production, make payments, buy numbers or change management settings; its screenshots do not establish production service health.

## Layout Principles

- [observed] The authenticated shell is height-bounded, safe-area aware, sidebar-based at desktop widths, and reserves bottom navigation space on compact screens. At viewport heights of `36rem` or less, section pages scroll their heading, content and footer together so chrome cannot consume the whole content area.
- [observed] `SectionPageLayout` aligns its heading, content and optional footer through the same `--page-inset`. This inset combines a `clamp(1rem, 4cqi, 3rem)` gutter with an `80rem` maximum content width; individual forms may use a narrower reading measure inside it.
- [observed] Heading and action rows wrap according to the actual workspace left after navigation and the assistant. At content-container widths of `40rem` or less, actions occupy their own row and align to the content start. Action labels may wrap, and buttons can grow vertically.
- [observed] Shared settings forms become two columns at `lg`; mobile content remains a single readable column with 16px inputs to avoid focus zoom.
- [observed] Authentication uses `min-h-dvh` and natural document scrolling. The centered form has a `25rem` maximum width; the optional arcade remains in a footer disclosure on every screen size.
- [design rule] Give shrinking grid and flex children `min-width: 0`; wrap long labels and values at the owning component. Keep tables or code that require horizontal comparison inside a local scroll region. Their width must not force the surrounding page to scroll sideways.
- [design rule] Separate sections with space and, where needed, a quiet surface or one divider. Reserve visible boundaries for controls and meaningful groups; do not stack decorative frames.

### Plugin pages

First-party plugin pages use the host application's appearance providers and semantic UI primitives. Use `SectionPageLayout` for the plugin workspace, `Card` for a group of actions, and `Button` and `Input` for controls. State colors use semantic roles. Theme presets, light and dark mode, typography, radius, and scale are selected once in the host settings and inherited by plugin content and overlays.

A public plugin route that also works in the signed-in console uses `PluginRouteShell` and marks `staticData.pluginShell`. This gives signed-in users the existing console navigation and theme drawer and gives public visitors the standard public header. An authenticated-only plugin route already inherits the console shell from its parent. External linked sites have their own document and need their own theme integration.

### Settings workspace

Settings use a quiet 15.5rem directory beside a form area with a 60rem maximum
width. Below 1024px, a single directory button opens the existing sheet; the
breadcrumb reserves space for it. Headings, fields and save actions share the
page inset. Inputs have a 44px minimum height, while descriptions use readable
13px text. Forms and returned read-only values become one column when their
content container narrows.

Site identity is always visible, with the name, address and logo fields beside
a live name/address preview. Page content and legal documents use disclosures.
Assistant settings use underline tabs. A quiet reset action and primary save
action remain in the existing footer; drafts, validation, navigation guards and
server-controlled writability retain their current behavior. These layout rules
describe the implementation; they do not establish browser or production
acceptance.

Servers that declare limited settings capabilities show the current section's
supported controls first, followed by labelled read-only values. Deployment
configuration is identified explicitly, and unavailable sections have no false
save action. Background refresh updates untouched fields while preserving
drafts; edits made during a save remain pending after that request completes.

Route loading uses a full-viewport brand mark and an indeterminate progress line,
so the homepage footer stays below the waiting surface. Error pages inherit the
selected palette and use a compact status, recovery actions and a small signal
diagram. Technical diagnostics are available in an expandable section.

### Developer and wallet workspaces

The developer page uses a sticky reference navigation column beside its integration workspace. At `62rem` or less in the `developers` container, navigation becomes a wrapping row above the workspace. A copyable API base URL precedes the request builder; protocol tabs span the builder. Model/prompt fields sit beside the code preview when the inner `developer-content` container reaches `44rem`, and stack below that width. Endpoint rows stack at `32rem` or less in the same inner container. These breakpoints follow usable workspace width rather than the browser viewport. Language selection and copying sit in the preview header. Fine rules separate workspace groups and endpoint rows, while the pricing and OAuth references retain their source links and expandable integration prompts.

The wallet separates balance, payment, subscriptions and rewards with wider gaps. Balance and quote figures use larger tabular numerals; the quote groups the exact charge, discount code and wallet credit on one muted surface. Payment methods, quote review, explicit confirmation, order recovery and status refresh retain their existing behavior. Visual grouping does not add financial data or authorize a payment.

### Reflow and zoom review

Reflow checks must record the mechanism being tested. A narrow viewport, native browser zoom, and a root-font override exercise different layout constraints; one result does not establish the others. [WCAG 1.4.4](https://www.w3.org/WAI/WCAG22/Understanding/resize-text.html) requires usable text resizing up to 200%, while [WCAG 1.4.10](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html) specifies reflow at 320 CSS pixels for vertically scrolling content, with exceptions for content that needs a two-dimensional layout.

The [layout review script](scripts/layout-reflow-review.mjs) defines the following checks. These are execution targets, not a record of passing results.

| Method              | Scenarios                                                              | Evidence to inspect                                                                                            |
| ------------------- | ---------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Viewport sizing     | 1440×900, 390×844, 320×740, 844×390; light mode plus dark phone layout | Shared left edges, local rather than document overflow, wrapped controls, and reachable content/footer actions |
| Native browser zoom | 125%, 150%, 175%, 200%; 400% from a 1280-pixel-wide window             | Requested and read-back zoom factor, reduced CSS viewport, screenshots and focus/reachability results          |
| Root font size      | Twice the initial computed root size at 1440×900                       | Text and controls can grow without clipping; report this as a root-font override, not browser text-only zoom   |

The script covers API keys, users, wallet, developers, system information settings, and sign-in with isolated local fixtures. It checks initial and expanded filter layouts, content/header/footer alignment, horizontal overflow, and whether ending controls can be scrolled into view and focused. Native zoom uses a temporary Chromium extension through [`chrome.tabs.setZoom`](https://developer.chrome.com/docs/extensions/reference/api/tabs#method-setZoom), reads the factor back, and checks the resulting CSS viewport. It does not substitute CSS transforms or device-pixel-ratio changes for browser zoom.

Run the review from `apps/web` with separate debug and production-preview servers. Start the debug server on port 4174 as shown above. In a second terminal:

```sh
bun run build && bun run preview --port 4175
```

With both servers running, use Playwright 1.56.1 and its installed Chromium build:

```sh
LAYOUT_REVIEW_OUTPUT=/tmp/lmm-layout-review node scripts/layout-reflow-review.mjs
```

`LAYOUT_REVIEW_OUTPUT` is required. Set `PLAYWRIGHT_MODULE` to the installed Playwright module when it is outside the project. `LAYOUT_CONSOLE_ORIGIN` and `LAYOUT_PUBLIC_ORIGIN` may select different loopback ports; the script requires distinct `http://127.0.0.1` origins.

Review the saved screenshots as well as the measured results. Report each executed scenario and any failures against its tested revision; an unrun scenario stays unverified. These fixtures establish local layout evidence, not production login/payment behavior or complete accessibility conformance.

## Motion & Interaction

The homepage follows the owner's [Motion Skills collection](https://github.com/LIghtJUNction/motion-skills) for attention, subtraction and purposeful motion. Existing particle geometry carries the visual identity; titles, actions and quiet space establish the hierarchy. The application owns rendering, navigation and accessible controls.

- The homepage uses one neutral charcoal stage, measured typography, a primary account action and secondary pricing entrance. Its dedicated homepage-canvas.css owns the layout without importing the retired homepage cascade.
- The opening orbit, sphere and three-plane field share 4,608 immutable sample identities. They precede the existing provider marks and three feature chapters. The renderer draws at most 4,800 samples in a compact canvas or 12,000 in a wide canvas. A flat ground and depth contrast replace the former halo; continuous morphs retain a quiet silhouette.
- Desktop chapter navigation follows the same Home, Store, Ecosystem and Future order as native scrolling. A quiet line beneath each chapter follows the same scroll progress as the sculpture, and the scroll distance derives from the number of displayed chapters. Small screens, windows no taller than 760px, reduced-motion preferences and an unavailable renderer use readable stacked sections. Pause, hidden-page and offscreen behavior remain owned by one animation loop.
- Homepage headings stay sharp while chapters crossfade over 180ms. Each chapter uses a title and its destination; explanatory paragraphs and repeated feature lists are omitted. Compact layouts bring the main action into view with shorter top spacing. Operational pages keep working text sharp: 220ms opacity and small positional changes. Data rows appear together. Avoid whole-page filters, decorative table cascades and animation that delays a control.
- Menus and popovers use 150ms, 4px travel and a 0.98 scale; sheets use 200ms and a 16px offset. Existing Base UI focus management, Escape handling and restoration stay authoritative. Reduced motion disables the associated animation.
- Coarse pointers receive at least 44px button and tab targets. Hover, focus and pressed states remain distinct without changing surrounding layout. Inputs use the same short transition rhythm and retain readable mobile text.
- Copy actions keep focus while pending, announce completion without exposing the copied value, and show a recoverable error when both clipboard paths fail. Fallback copying restores the original focus and text selection.

These rules describe the implementation. Cloud browser evidence records the actual responsive and interaction checks for each delivered revision.

## Accessibility

- [observed] The authenticated layout includes a skip-to-main control and semantic layout regions.
- [observed] Shared feedback primitives pair icons with text and explicit actions.
- [inferred confidence=high] Every icon-only action needs an accessible name and tooltip where recognition is not universal. Status requires text/icon in addition to color.
- [inferred confidence=high] Preserve keyboard reachability, focus after dialogs/sheets, comfortable compact-screen hit targets, and readable light/dark contrast.

## Frontend behavior boundaries

These rules describe browser behavior. Live server capabilities determine which operations are available; the store compatibility routes include real backend operations and must be verified against the enabled Core and extension services. Pages, mocks, fixtures and browser receipts alone cannot establish backend availability, payment settlement or production acceptance. Current server contracts live in the module READMEs, including [tool market](../../services/extensions/internal/modules/toolmarket/README.md); financial safeguards belong to the [payment contract](../../docs/payment-money-contract.md).

### Navigation, motion and optional experiences

- Keep homepage destinations as ordinary links with click and Enter activation. Scrolling moves the page; it does not open another destination.
- Use one mobile scroll-chrome provider per layout. Menus, dialogs, text editing and short pages remain reachable; route/keyboard changes reset hiding. Hidden chrome is inert and releases reserved height. Respect explicit scroll roots, ignore markers and reduced motion.
- Waiting companions are optional local play after four seconds. They never delay output/navigation, send network requests, award rewards or move money. Reset per task, preserve 48px controls, accessible status and restored focus; collapsing play does not cancel the task.
- Shared shader surfaces use at most one GPU context, bounded initial resolution and frame rate, offscreen/hidden pausing and a static reduced-motion fallback. Preserve generated-source attribution/checksums and composition sync checks. They must not obstruct controls or imply financial status.
- Signal Path is optional play, never an authentication or anti-bot gate. Agent identity is self-reported. Publishing requires the signed-in user and explicit confirmation; WebMCP state excludes claim tokens and private email. A local game or submission UI does not establish ranked-server availability.

Sources: `src/features/home/home-landing.tsx`, `src/components/layout/lib/mobile-scroll-controller.ts`, `src/components/wait-companion.tsx`, `src/components/shaders/shader-policy.ts`, `src/features/signal-game/webmcp.ts` and their adjacent tests.

### Assistant and tool consent

- OpenUI accepts only its bounded Stack, Metric, BarChart, DataTable and ConsoleLink catalog. No arbitrary HTML, script, forms or network actions. Keep units consistent, distinguish missing values from zero, retain Markdown explanation and show source fallback on invalid output. Streaming content is noninteractive; a navigation link does not complete a business action.
- Preference actions are bound to the current user/session and run at most once. Mode/theme previews expire without saving; language/currency patch only their fields, and currency changes display only. Undo touches matching fields from the latest action and preserves later manual changes. Prepared actions are not successful receipts; failed or uncertain writes are not replayed.
- Human handoff scopes requests/polling to the visible user, session and conversation and discards stale responses. Takeover pauses AI and disables old operation cards. A saved request does not promise a human is available. Administrative actions keep their actual confirmation and receipt paths, including explicitly validated chat confirmation where implemented; ambiguity does not authorize replay.
- Tool-policy edits remain drafts until saved. Group disable wins; unavailable policy never enables tools. Gate advanced rules on advertised capabilities, preserve drafts on conflicts and require review instead of silent retry or broader permissions.
- Connection secrets stay in transient account-scoped component state, outside caches and JSON previews. Copy requires explicit action; account/provider switches, hiding, expiry or revocation clear them, with a five-minute display limit. Failed permission reads are failures, not empty grants. Failed delegation preserves the original once-only token instead of minting a replacement. Disconnecting does not cancel or refund accepted work.
- Login and installed connections do not authorize paid calls. Consent names the client, tool version, permissions, price ceiling, finite budget and expiry; unsupported quotes are never shown as free. Preserve exact integers and raw business JSON through editing and locale changes. Browser validation does not replace server authorization.
- A submitted call freezes parameters and request identity. Confirm each paid round; after network errors or unknown/unsettled results, query or retry that same identity. Only an explicit refusal before execution permits edited parameters and a new identity. Show immutable pricing/usage evidence; provider-reported or unknown usage is not platform-verified.

Sources: `src/components/ai-elements/openui/policy.ts`, `src/features/assistant/use-assistant-ui-preferences.ts`, `use-assistant-support.ts`, `src/features/system-settings/content/assistant-tool-policy-editor.tsx`, and `src/features/tool-market/{connections.tsx,service-editor.tsx,invoke-body.ts,call-utils.ts}` with their focused tests. UI presets, old MetaMCP descriptions and paid-test examples do not establish supported server capabilities.

This section consolidates the useful browser constraints from sixteen former guides in the [fixed source revision](https://github.com/TokenNotIncluded/lmm-api/tree/c33503f212cbcfab0695d554f57b5153cd4f3bfd/docs): `frontend-design`, `home-directory-navigation`, `mobile-scroll-chrome`, `waiting-experience`, `shaders`, `games/signal-path`, `assistant-openui`, `assistant-ui-preferences`, `assistant-human-support`, `assistant-tool-policy`, `tool-market-connections`, `tool-market-guide`, `tool-market-metamcp`, `tool-market-metering`, `tool-market-paid-test-mcp` and `tool-market-provider-presets`. Historical commands and deployment claims remain history; current source and versioned contracts determine behavior.

## Source references

- `components.json`
- `src/styles/index.css`, `src/styles/theme.css`, `src/styles/forge-tokens.css`
- `src/styles/console-editorial.css`, `src/styles/console-pages.css`
- `src/components/ui/card.tsx`
- `src/components/layout/components/authenticated-layout.tsx`
- `src/components/layout/components/section-page-layout.tsx`
- `src/features/system-settings/components/settings-form-layout.tsx`
- `src/components/error-state.tsx`
- `src/features/developers/page.tsx`, `src/features/developers/request-builder.css`
- `src/features/wallet/index.tsx`, `src/features/wallet/components/native-wallet-checkout.tsx`
- `src/features/auth/auth-layout.tsx`, `src/features/auth/auth-mobile.css`
- `src/features/pricing/index.tsx`, `src/features/pricing/pricing-editorial.css`

## Known Gaps & Exceptions

- [inferred confidence=medium] The source-level observations in this guide do not record a visual acceptance result. Runtime contrast, touch targets, text expansion, focus restoration, reduced motion, and the relevant reflow/zoom scenarios require rendered verification for each changed surface.
- [inferred confidence=medium] A feature may depart from console density only when its own confirmed product declaration or first-party reference explicitly introduces a different visual world.

### Language Model Mesh logo

- [observed] The default brand is LMM API (Language Model Mesh, 语言模型网络). Its folded ribbon symbol and geometric lettering are editable SVG adaptations of the user-supplied master in `.github/assets/lmm-api-source.png`; shared paths live in `.github/assets/logo-geometry.json`.
- [observed] React components inherit `currentColor`, with neutral opacity/gradients for the folds. No external image or font request is needed for built-in branding. Public headers, sidebars and footers retain their existing compact-symbol or wordmark layout.
- [observed] Built-in cached names and logo URLs normalize to LMM API. Tenant-defined names and logos remain configured. Favicon and touch icon derive from the same symbol on a light square.

### Shape, navigation and surfaces

- [observed] The default preset uses a soft `--radius` of 0.75rem. The shared `--cut-size` token remains available to brand geometry; console page titles and homepage section headings use plain type without a prefixed cut mark. Named presets and the user's radius axis continue to override the default.
- [observed] The console sidebar uses a theme-derived tonal surface in both modes. The selected destination uses the secondary container/foreground pair and rounded corners, with an unclipped keyboard focus ring.
- [observed] Homepage and console titles use weight 600 with tight tracking. The homepage uses its neutral charcoal stage, one primary account action, a secondary pricing link and visible keyboard focus rings.
- [observed] `--font-sans` names the bundled family `'Public Sans Variable'` first, followed by a deterministic CJK sans stack. The user's font axis selects the body face through `--font-body`.
- [observed] Console cards and the sidebar shell use flat tonal surfaces without decorative borders or shadows. Passive cards stay still on hover; selection and focus remain attached to the relevant controls.

### Global homepage

The global homepage leads with sign-in or the authenticated console destination.
Pricing remains a secondary link. Its four chapters cover Home, Store, Ecosystem
and Future; the homepage does not promote the tool market. Navigation settings
continue to control the optional developer, directory and pricing links.

The existing point field keeps the provider, store and exploratory sculptures.
Working text stays sharp, while chapter navigation shows the actual progression
through the shared scene. Desktop layouts use the existing sticky stage; phones,
short screens and reduced-motion preferences retain readable stacked sections.
Pause, hidden-page and offscreen handling stay with the existing animation loop.
These are implementation decisions; browser review records the rendered result.

### Mainland edition

The mainland entry resolves authentication before showing SSMCP. Anonymous
visitors see the sign-in form; signed-in visitors enter SSMCP. The only product
navigation is SSMCP, the configured traffic products, the buyer's orders and
payment. Registration, account recovery, OAuth callbacks and legal consent remain
available as authentication requirements. Unknown and retired page paths return
to SSMCP. Login redirects preserve only these destinations and the existing OAuth
continuation routes.

The traffic store reuses Store checkout, buyer order recovery and wallet payment.
It preserves the selected SKU and quantity across login. Its server-owned SKU
bindings filter products and orders; hiding a link is not its authorization
boundary. Cross-tab sign-out and account changes use the shared session reconciler.

Created and recovered checkout results show the order's quantity and total before
the payment action. The total comes from the frozen order amount and uses the
shared currency formatter; changing the current catalogue price does not change
the displayed order total.

### Console interactions

Log filters keep validation feedback visible when the mobile drawer closes.
Applying the same filters from a later page returns to the first page without
refreshing the old page. User management keeps one visible apply action per
layout. Channel actions follow the same visual and keyboard order: edit, toggle,
test, then secondary actions, with delete last.

Settings search shows permitted, supported settings before a query is entered.
Clearing a query restores that list. Operations errors use the shared safe error
description and disable the retry control while its request is pending.

### Quiet shared interface

The interface uses spacing, typography and semantic accents to make the next
action clear. Default light surfaces are cool white; dark surfaces are charcoal.
Named themes, radius, density and typography remain user choices. Tables and
passive cards stay still while reading; feedback belongs to the interacted
control. Financial forms and authentication retain native controls and explicit
state.

The login form stays within a 25rem column, scrolls on short screens and keeps
branding, language and theme controls in the header. Password recovery sits beside
its field and registration below the form. Mainland authentication omits the
optional global game disclosure and unrelated navigation. Configured legal
consent retains translated links and its explicit checkbox.

Public pricing retains its sticky search/filter toolbar, tabular model data,
visible selected filters and existing price, cache, comparison and payment
sources. Shared controls and semantic theme files apply these conventions;
homepage styles live in `forge-home.css`.

### Material accent roles

The default palette uses blue for primary actions, green for success, amber for warnings, purple for privileged roles, and red for destructive states. Roles retain text/icons; color alone never communicates permissions or money state. Named presets, font, radius, scale and layout remain user choices. User records separate identity, account state and exact wallet units; overview metric icons use primary/info/tertiary tonal containers. Sidebar selection follows the chosen palette instead of forcing a fixed charcoal/coral theme. Reference: https://m3.material.io/styles/color/the-color-system/ .
