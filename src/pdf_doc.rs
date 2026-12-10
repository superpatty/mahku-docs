//! An open PDF in the viewer: page layout, scroll position, zoom, the current
//! page, and a bounded cache of rendered pages.
//!
//! Everything here is plain state; rendering itself happens elsewhere (a
//! [`PdfEngine`](crate::pdf_engine::PdfEngine) driven by the app's tasks).
//!
//! # Layout
//!
//! Pages are stacked top to bottom with [`PAGE_GAP`] logical pixels around
//! them. A zoom of 1.0 (100%) shows a page at its physical size on a 96 DPI
//! screen: one PDF point is [`POINTS_TO_PIXELS`] logical pixels. "Fit width"
//! picks the zoom at which the widest page fills the viewport.
//!
//! # Lazy rendering
//!
//! Only the pages in and around the viewport (one viewport height above and
//! below) are rendered, at the window's scale factor so text stays sharp on
//! high-DPI screens. Rendered pages are cached up to [`CACHE_BUDGET_BYTES`];
//! when the cache is over budget, the pages farthest from the current page
//! are dropped first, and pages near the viewport are never dropped.
//!
//! # Stale results
//!
//! A render result is applied only if it belongs to the current
//! *generation*. Changing the zoom or the scale factor starts a new
//! generation, so results that were in flight for the old size are ignored
//! (and the engine skips queued renders whose [`RenderTicket`] went stale).
//! Until the new render arrives, the old image is shown stretched to the new
//! size, so zooming never flashes blank pages. Results for another document
//! never reach this one: the app checks the [`DocId`] first.
//!
//! # Typed zoom
//!
//! The toolbar's zoom percentage can be edited: [`PdfDoc::edit_zoom`] starts a
//! *draft* holding the current percentage, the field's text replaces it as
//! the user types, and [`PdfDoc::submit_zoom`] applies it if it parses
//! ([`parse_zoom_percent`]), clamped to [`MIN_ZOOM`]..=[`MAX_ZOOM`]. Any zoom
//! change made another way (buttons, shortcuts, fit width following a resize)
//! drops the draft, so the field never shows a stale value.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use iced::Size;
use iced::widget::image;

use crate::document::DocId;
use crate::pdf_engine::{PageSize, PdfError, RenderRequest, RenderTicket, RgbaPage};

/// Logical pixels per PDF point at 100% zoom (96 DPI / 72 points per inch).
pub const POINTS_TO_PIXELS: f32 = 96.0 / 72.0;

/// Space between pages, and around the stack of pages, in logical pixels.
pub const PAGE_GAP: f32 = 16.0;

/// Width kept free for the vertical scrollbar when fitting the width.
pub const SCROLLBAR_ALLOWANCE: f32 = 16.0;

/// The zoom levels "zoom in" and "zoom out" step through (1.0 = 100%).
pub const ZOOM_STEPS: [f32; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

/// The smallest zoom, also the lower limit for "fit width".
pub const MIN_ZOOM: f32 = ZOOM_STEPS[0];

/// The largest zoom, also the upper limit for "fit width".
pub const MAX_ZOOM: f32 = ZOOM_STEPS[ZOOM_STEPS.len() - 1];

/// The most pixels one page is rendered with (4096 x 4096). Larger pages are
/// rendered at a lower resolution and scaled up.
pub const MAX_PAGE_PIXELS: f32 = 4096.0 * 4096.0;

/// The longest side, in pixels, of one rendered page.
pub const MAX_PAGE_SIDE: f32 = 8192.0;

/// How many bytes of rendered pages are kept (256 MiB).
pub const CACHE_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// The viewport assumed until the real one is known.
pub const DEFAULT_VIEWPORT: Size = Size::new(800.0, 600.0);

/// Parses a typed zoom percentage: a whole number with optional surrounding
/// whitespace and an optional trailing `%`, such as `150`, ` 150 ` or `150%`.
/// The result is clamped to [`MIN_ZOOM`]..=[`MAX_ZOOM`] (25 to 500). Returns
/// `None` for empty text, anything else that is not a whole number, and
/// numbers too large to read (more than `u32::MAX`).
#[must_use]
pub fn parse_zoom_percent(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_suffix('%').unwrap_or(text).trim_end();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let percent: u32 = digits.parse().ok()?;
    Some(percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT))
}

/// [`MIN_ZOOM`] in percent.
pub const MIN_ZOOM_PERCENT: u32 = 25;

/// [`MAX_ZOOM`] in percent.
pub const MAX_ZOOM_PERCENT: u32 = 500;

/// How the zoom is chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// The widest page fills the viewport's width.
    FitWidth,
    /// A fixed zoom factor (1.0 = 100%).
    Scale(f32),
}

/// Whether the document is ready to show.
#[derive(Debug, Clone, PartialEq)]
pub enum PdfStatus {
    /// The engine is still opening the file.
    Loading,
    /// The page sizes are known; pages render on demand.
    Ready,
    /// The file could not be opened.
    Failed(PdfError),
}

/// A rendered page, ready for an `image` widget.
#[derive(Debug, Clone, PartialEq)]
pub struct PageImage {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// The pixels.
    pub handle: image::Handle,
}

impl PageImage {
    /// Wraps engine output without copying the pixels.
    #[must_use]
    pub fn from_rgba(page: RgbaPage) -> Self {
        Self {
            width: page.width,
            height: page.height,
            handle: image::Handle::from_rgba(page.width, page.height, page.pixels),
        }
    }

    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// An open PDF document.
#[derive(Debug)]
pub struct PdfDoc {
    id: DocId,
    path: PathBuf,
    status: PdfStatus,
    pages: Vec<PageSize>,
    /// The top of each page in logical pixels at the current zoom.
    tops: Vec<f32>,
    content_height: f32,
    zoom: Zoom,
    scale: f32,
    viewport: Size,
    scroll_y: f32,
    scale_factor: f32,
    current: usize,
    /// Where the last programmatic scroll goes and the page it shows, so the
    /// scroll event it causes keeps that page current (the last pages of a
    /// document cannot always scroll to the top of the view).
    expected: Option<(f32, usize)>,
    counter: Arc<AtomicU64>,
    generation: u64,
    images: HashMap<usize, PageImage>,
    errors: HashMap<usize, PdfError>,
    in_flight: HashSet<usize>,
    /// The text of the zoom field while the user edits it.
    zoom_draft: Option<String>,
}

impl Drop for PdfDoc {
    fn drop(&mut self) {
        // Renders still queued for this document are no longer wanted.
        self.counter.fetch_add(1, Ordering::AcqRel);
    }
}

impl PdfDoc {
    /// A document whose file is being opened.
    #[must_use]
    pub fn loading(path: PathBuf) -> Self {
        Self {
            id: DocId::next(),
            path,
            status: PdfStatus::Loading,
            pages: Vec::new(),
            tops: Vec::new(),
            content_height: PAGE_GAP,
            zoom: Zoom::FitWidth,
            scale: 1.0,
            viewport: DEFAULT_VIEWPORT,
            scroll_y: 0.0,
            scale_factor: 1.0,
            current: 0,
            expected: None,
            counter: Arc::new(AtomicU64::new(0)),
            generation: 0,
            images: HashMap::new(),
            errors: HashMap::new(),
            in_flight: HashSet::new(),
            zoom_draft: None,
        }
    }

    /// This document's identity.
    #[must_use]
    pub fn id(&self) -> DocId {
        self.id
    }

    /// The file being viewed.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file name for display, falling back to the full path.
    #[must_use]
    pub fn display_name(&self) -> String {
        crate::document::Document::new(self.path.clone()).display_name()
    }

    /// Whether the document is loading, ready or failed.
    #[must_use]
    pub fn status(&self) -> &PdfStatus {
        &self.status
    }

    /// The number of pages (0 until the document is open).
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The zero-based index of the page shown at the top of the view.
    #[must_use]
    pub fn current_page(&self) -> usize {
        self.current
    }

    /// "Page N of M" for the toolbar.
    #[must_use]
    pub fn page_label(&self) -> String {
        format!("Page {} of {}", self.current + 1, self.pages.len())
    }

    /// How the zoom is chosen.
    #[must_use]
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// The zoom in effect (1.0 = 100%), also for "fit width".
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The zoom in effect as a whole percentage, such as "125%".
    #[must_use]
    pub fn zoom_label(&self) -> String {
        format!("{}%", self.zoom_percent())
    }

    /// The zoom in effect as a whole number of percent, such as 125.
    #[must_use]
    pub fn zoom_percent(&self) -> u32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the scale is positive and at most MAX_ZOOM"
        )]
        let percent = (self.scale * 100.0).round() as u32;
        percent
    }

    /// The text of the zoom field while the user is editing it.
    #[must_use]
    pub fn zoom_draft(&self) -> Option<&str> {
        self.zoom_draft.as_deref()
    }

    /// The window's scale factor pages are rendered for.
    #[must_use]
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// The current render generation; see the [module docs](self).
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// A ticket for renders requested now.
    #[must_use]
    pub fn ticket(&self) -> RenderTicket {
        RenderTicket::new(self.counter.clone(), self.generation)
    }

    /// The latest rendered image of `page`, possibly at an older zoom.
    #[must_use]
    pub fn image(&self, page: usize) -> Option<&PageImage> {
        self.images.get(&page)
    }

    /// Why `page` could not be rendered at the current zoom, if it failed.
    #[must_use]
    pub fn page_error(&self, page: usize) -> Option<&PdfError> {
        self.errors.get(&page)
    }

    /// The number of cached page images.
    #[must_use]
    pub fn cached_pages(&self) -> usize {
        self.images.len()
    }

    /// Whether a render of `page` is in flight for the current generation.
    #[must_use]
    pub fn is_rendering(&self, page: usize) -> bool {
        self.in_flight.contains(&page)
    }

    /// The engine opened the file and reported its page sizes.
    pub fn opened(&mut self, pages: Vec<PageSize>) {
        self.status = PdfStatus::Ready;
        self.pages = pages;
        self.current = 0;
        self.scroll_y = 0.0;
        self.expected = None;
        self.relayout();
    }

    /// The file could not be opened.
    pub fn failed(&mut self, error: PdfError) {
        self.status = PdfStatus::Failed(error);
    }

    // Layout -------------------------------------------------------------

    /// The displayed size of `page` in logical pixels.
    #[must_use]
    pub fn page_size(&self, page: usize) -> Size {
        let size = self.pages[page];
        let factor = self.scale * POINTS_TO_PIXELS;
        Size::new(size.width * factor, size.height * factor)
    }

    /// The top of `page` in logical pixels from the top of the content.
    #[must_use]
    pub fn page_top(&self, page: usize) -> f32 {
        self.tops[page]
    }

    /// The height of all pages and gaps, in logical pixels.
    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.content_height
    }

    /// The width the widest page needs, gaps included, in logical pixels.
    #[must_use]
    pub fn content_width(&self) -> f32 {
        self.widest_points() * self.scale * POINTS_TO_PIXELS + 2.0 * PAGE_GAP
    }

    /// The viewport size last reported by the view.
    #[must_use]
    pub fn viewport(&self) -> Size {
        self.viewport
    }

    /// The vertical scroll offset last reported by the view.
    #[must_use]
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    fn widest_points(&self) -> f32 {
        self.pages.iter().map(|page| page.width).fold(0.0, f32::max)
    }

    fn fit_width_scale(&self) -> f32 {
        let widest = self.widest_points() * POINTS_TO_PIXELS;
        let available = self.viewport.width - 2.0 * PAGE_GAP - SCROLLBAR_ALLOWANCE;
        if widest > 0.0 && available > 0.0 {
            (available / widest).clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        }
    }

    fn target_scale(&self) -> f32 {
        match self.zoom {
            Zoom::FitWidth => self.fit_width_scale(),
            Zoom::Scale(scale) => scale,
        }
    }

    fn relayout(&mut self) {
        self.scale = self.target_scale();
        let factor = self.scale * POINTS_TO_PIXELS;
        let mut y = PAGE_GAP;
        self.tops = self
            .pages
            .iter()
            .map(|page| {
                let top = y;
                y += page.height * factor + PAGE_GAP;
                top
            })
            .collect();
        self.content_height = y;
    }

    fn max_scroll(&self) -> f32 {
        (self.content_height - self.viewport.height).max(0.0)
    }

    /// The page whose slot (the page plus the gap above it) contains `y`.
    fn page_at(&self, y: f32) -> usize {
        self.tops
            .partition_point(|&top| top - PAGE_GAP <= y)
            .saturating_sub(1)
    }

    /// The pages that intersect `top..bottom` (logical pixels).
    fn pages_between(&self, top: f32, bottom: f32) -> Range<usize> {
        if self.pages.is_empty() {
            return 0..0;
        }
        let first = self.page_at(top.max(0.0));
        let last = self.page_at(bottom.max(0.0));
        first..last + 1
    }

    /// The pages in the viewport.
    #[must_use]
    pub fn visible_pages(&self) -> Range<usize> {
        self.pages_between(self.scroll_y, self.scroll_y + self.viewport.height)
    }

    /// The pages that are rendered and kept: the viewport plus one viewport
    /// height above and below.
    #[must_use]
    pub fn nearby_pages(&self) -> Range<usize> {
        let height = self.viewport.height;
        self.pages_between(self.scroll_y - height, self.scroll_y + 2.0 * height)
    }

    // Viewport, scrolling and navigation ---------------------------------

    /// The view reported its size. Returns where to scroll when the zoom
    /// changed because of it (fit width).
    pub fn set_viewport(&mut self, size: Size) -> Option<f32> {
        if size == self.viewport || size.width <= 0.0 || size.height <= 0.0 {
            return None;
        }
        self.viewport = size;
        self.rezoom(self.zoom)
    }

    /// The view scrolled to `offset_y`.
    pub fn scrolled(&mut self, offset_y: f32) {
        self.scroll_y = offset_y;
        match self.expected {
            Some((expected, page)) if (offset_y - expected).abs() < 1.0 => self.current = page,
            _ => {
                self.expected = None;
                let at_bottom = self.max_scroll() > 0.0 && offset_y >= self.max_scroll() - 1.0;
                self.current = if at_bottom {
                    self.pages.len().saturating_sub(1)
                } else {
                    self.page_at(offset_y)
                };
            }
        }
    }

    /// Makes `page` current and returns where to scroll to show it.
    pub fn go_to(&mut self, page: usize) -> Option<f32> {
        if self.status != PdfStatus::Ready || self.pages.is_empty() {
            return None;
        }
        let page = page.min(self.pages.len() - 1);
        let offset = (self.tops[page] - PAGE_GAP).clamp(0.0, self.max_scroll());
        self.current = page;
        self.scroll_y = offset;
        self.expected = Some((offset, page));
        Some(offset)
    }

    /// Scrolls by `delta` logical pixels (negative is up), within the
    /// content. Returns where to scroll, or `None` if the view cannot move.
    pub fn scroll_by(&mut self, delta: f32) -> Option<f32> {
        if self.status != PdfStatus::Ready {
            return None;
        }
        let offset = (self.scroll_y + delta).clamp(0.0, self.max_scroll());
        if (offset - self.scroll_y).abs() < f32::EPSILON {
            return None;
        }
        self.expected = None;
        self.scrolled(offset);
        Some(offset)
    }

    /// Goes to the next page.
    pub fn next_page(&mut self) -> Option<f32> {
        self.go_to(self.current + 1)
    }

    /// Goes to the previous page.
    pub fn previous_page(&mut self) -> Option<f32> {
        self.go_to(self.current.saturating_sub(1))
    }

    /// Goes to the first page.
    pub fn first_page(&mut self) -> Option<f32> {
        self.go_to(0)
    }

    /// Goes to the last page.
    pub fn last_page(&mut self) -> Option<f32> {
        self.go_to(usize::MAX)
    }

    // Zoom ------------------------------------------------------------------

    /// Zooms to the next step above the current zoom.
    pub fn zoom_in(&mut self) -> Option<f32> {
        self.zoom_draft = None;
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .find(|&step| step > self.scale + 0.005)?;
        self.rezoom(Zoom::Scale(next))
    }

    /// Zooms to the next step below the current zoom.
    pub fn zoom_out(&mut self) -> Option<f32> {
        self.zoom_draft = None;
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .rev()
            .find(|&step| step < self.scale - 0.005)?;
        self.rezoom(Zoom::Scale(next))
    }

    /// Fits the widest page to the viewport's width.
    pub fn fit_width(&mut self) -> Option<f32> {
        self.zoom_draft = None;
        self.rezoom(Zoom::FitWidth)
    }

    /// Starts editing the zoom percentage: the draft holds the current
    /// value. Returns `false` (and changes nothing) unless the document is
    /// open and has pages, which is when the toolbar shows the zoom.
    pub fn edit_zoom(&mut self) -> bool {
        if self.status != PdfStatus::Ready || self.pages.is_empty() {
            return false;
        }
        self.zoom_draft = Some(self.zoom_percent().to_string());
        true
    }

    /// The zoom field's text changed. Ignored unless the zoom is being
    /// edited (a late edit after the draft was dropped).
    pub fn set_zoom_draft(&mut self, text: String) {
        if let Some(draft) = &mut self.zoom_draft {
            *draft = text;
        }
    }

    /// Stops editing the zoom without changing it.
    pub fn cancel_zoom_edit(&mut self) {
        self.zoom_draft = None;
    }

    /// Applies the typed zoom, if it parses, as a fixed scale (leaving fit
    /// width, like the zoom buttons). Editing ends either way; invalid or
    /// empty text leaves the zoom as it was. Returns where to scroll if the
    /// layout changed.
    pub fn submit_zoom(&mut self) -> Option<f32> {
        let percent = parse_zoom_percent(&self.zoom_draft.take()?)?;
        #[allow(clippy::cast_precision_loss, reason = "the percentage is at most 500")]
        let scale = percent as f32 / 100.0;
        self.rezoom(Zoom::Scale(scale))
    }

    /// Applies `zoom`, keeping the top of the view on the same spot of the
    /// current page. Returns where to scroll if the layout changed.
    fn rezoom(&mut self, zoom: Zoom) -> Option<f32> {
        let old_zoom = std::mem::replace(&mut self.zoom, zoom);
        let scale = self.target_scale();
        if old_zoom != zoom || (scale - self.scale).abs() >= f32::EPSILON {
            // The zoom changed some other way: what was typed is stale.
            self.zoom_draft = None;
        }
        if self.status != PdfStatus::Ready || (scale - self.scale).abs() < f32::EPSILON {
            self.scale = scale;
            return None;
        }

        // Where the top of the view is relative to the current page: a share
        // of the page's height, or a fixed distance when it is in the gap above.
        let page = self.current.min(self.pages.len().saturating_sub(1));
        let anchor = self.pages.get(page).map(|_| {
            let delta = self.scroll_y - self.tops[page];
            let height = self.page_size(page).height.max(1.0);
            (delta, height)
        });

        self.relayout();
        self.invalidate();

        let offset = anchor.map_or(0.0, |(delta, old_height)| {
            let moved = if delta < 0.0 {
                delta
            } else {
                delta / old_height * self.page_size(page).height
            };
            (self.tops[page] + moved).clamp(0.0, self.max_scroll())
        });
        self.scroll_y = offset;
        self.expected = Some((offset, page));
        Some(offset)
    }

    /// The window's scale factor changed; pages are re-rendered for it.
    pub fn set_scale_factor(&mut self, scale_factor: f32) {
        if scale_factor.is_finite()
            && scale_factor > 0.0
            && (scale_factor - self.scale_factor).abs() > f32::EPSILON
        {
            self.scale_factor = scale_factor;
            self.invalidate();
        }
    }

    /// Starts a new generation: results in flight are now stale.
    fn invalidate(&mut self) {
        self.generation += 1;
        self.counter.store(self.generation, Ordering::Release);
        self.in_flight.clear();
        self.errors.clear();
    }

    // Rendering -------------------------------------------------------------

    /// The bitmap size `page` is rendered at: its displayed size times the
    /// scale factor, limited to [`MAX_PAGE_PIXELS`] and [`MAX_PAGE_SIDE`].
    #[must_use]
    pub fn render_size(&self, page: usize) -> (u32, u32) {
        let size = self.page_size(page);
        let width = (size.width * self.scale_factor).max(1.0);
        let height = (size.height * self.scale_factor).max(1.0);
        let limit = (MAX_PAGE_PIXELS / (width * height))
            .sqrt()
            .min(MAX_PAGE_SIDE / width.max(height))
            .min(1.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "both values are positive and at most MAX_PAGE_SIDE"
        )]
        let pixels = |value: f32| (value * limit).round().max(1.0) as u32;
        (pixels(width), pixels(height))
    }

    /// Render requests for nearby pages that have no image at the current
    /// size yet, the visible ones first. The pages are marked in flight, so
    /// calling this again does not repeat them.
    pub fn wanted_renders(&mut self) -> Vec<RenderRequest> {
        if self.status != PdfStatus::Ready {
            return Vec::new();
        }
        let visible = self.visible_pages();
        let nearby = self.nearby_pages();
        let mut order: Vec<usize> = nearby.collect();
        order.sort_by_key(|&page| (!visible.contains(&page), page.abs_diff(self.current)));

        let mut requests = Vec::new();
        for page in order {
            let (width, height) = self.render_size(page);
            let fresh = self
                .images
                .get(&page)
                .is_some_and(|image| (image.width, image.height) == (width, height));
            if fresh || self.in_flight.contains(&page) || self.errors.contains_key(&page) {
                continue;
            }
            self.in_flight.insert(page);
            requests.push(RenderRequest {
                doc: self.id,
                page,
                width,
                height,
            });
        }
        requests
    }

    /// A render finished. Returns `false` (and changes nothing) when the
    /// result is stale: it was requested for an older generation.
    pub fn rendered(
        &mut self,
        page: usize,
        generation: u64,
        result: Result<PageImage, PdfError>,
    ) -> bool {
        if generation != self.generation || page >= self.pages.len() {
            return false;
        }
        self.in_flight.remove(&page);
        match result {
            Ok(image) => {
                self.images.insert(page, image);
                self.evict();
            }
            // Asked again by the next `wanted_renders`.
            Err(PdfError::Cancelled) => {}
            Err(error) => {
                self.errors.insert(page, error);
            }
        }
        true
    }

    /// Drops far-away images until the cache fits its budget.
    fn evict(&mut self) {
        let mut total: usize = self.images.values().map(PageImage::bytes).sum();
        if total <= CACHE_BUDGET_BYTES {
            return;
        }
        let keep = self.nearby_pages();
        let mut candidates: Vec<usize> = self
            .images
            .keys()
            .copied()
            .filter(|page| !keep.contains(page))
            .collect();
        candidates.sort_by_key(|&page| std::cmp::Reverse(page.abs_diff(self.current)));
        for page in candidates {
            if total <= CACHE_BUDGET_BYTES {
                break;
            }
            if let Some(image) = self.images.remove(&page) {
                total -= image.bytes();
            }
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "test arithmetic on small positive sizes"
)]
mod tests {
    use super::*;

    const LETTER: PageSize = PageSize::new(612.0, 792.0);

    fn image(width: u32, height: u32) -> PageImage {
        PageImage::from_rgba(RgbaPage {
            width,
            height,
            pixels: vec![255; (width * height * 4) as usize],
        })
    }

    fn ready(pages: usize, viewport: Size) -> PdfDoc {
        let mut doc = PdfDoc::loading("docs/paper.pdf".into());
        let _ = doc.set_viewport(viewport);
        doc.opened(vec![LETTER; pages]);
        doc
    }

    /// Answers every wanted render with an image of the requested size.
    fn render_all(doc: &mut PdfDoc) -> usize {
        let requests = doc.wanted_renders();
        for request in &requests {
            let generation = doc.generation();
            assert!(doc.rendered(
                request.page,
                generation,
                Ok(image(request.width, request.height))
            ));
        }
        requests.len()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn starts_loading() {
        let doc = PdfDoc::loading("docs/paper.pdf".into());
        assert_eq!(doc.status(), &PdfStatus::Loading);
        assert_eq!(doc.path(), Path::new("docs/paper.pdf"));
        assert_eq!(doc.display_name(), "paper.pdf");
        assert_eq!(doc.page_count(), 0);
        assert_eq!(doc.zoom(), Zoom::FitWidth);
        assert_eq!(doc.viewport(), DEFAULT_VIEWPORT);
        assert!(close(doc.scale_factor(), 1.0));
        assert_eq!(doc.visible_pages(), 0..0);
        assert!(format!("{doc:?}").starts_with("PdfDoc {"));
    }

    #[test]
    fn nothing_happens_before_the_document_is_open() {
        let mut doc = PdfDoc::loading("a.pdf".into());
        assert_eq!(doc.wanted_renders(), vec![]);
        assert_eq!(doc.next_page(), None);
        assert_eq!(doc.zoom_in(), None, "no layout to change yet");
        assert_eq!(doc.zoom(), Zoom::Scale(1.1));
        assert_eq!(doc.set_viewport(Size::new(1000.0, 700.0)), None);
        doc.failed(PdfError::Invalid);
        assert_eq!(doc.status(), &PdfStatus::Failed(PdfError::Invalid));
        assert_eq!(doc.wanted_renders(), vec![]);
    }

    #[test]
    fn fit_width_fills_the_viewport() {
        let doc = ready(3, Size::new(1000.0, 700.0));
        assert_eq!(doc.status(), &PdfStatus::Ready);
        let width = doc.page_size(0).width;
        assert!(
            close(width, 1000.0 - 2.0 * PAGE_GAP - SCROLLBAR_ALLOWANCE),
            "{width}"
        );
        assert!(close(doc.content_width(), width + 2.0 * PAGE_GAP));
        let height = doc.page_size(0).height;
        assert!(close(doc.page_top(0), PAGE_GAP));
        assert!(close(doc.page_top(1), 2.0 * PAGE_GAP + height));
        assert!(close(doc.content_height(), 4.0 * PAGE_GAP + 3.0 * height));
        assert_eq!(doc.page_label(), "Page 1 of 3");
        assert_eq!(doc.zoom_label(), format!("{:.0}%", doc.scale() * 100.0));
    }

    #[test]
    fn fit_width_is_clamped_and_survives_odd_sizes() {
        let mut doc = ready(1, Size::new(60.0, 600.0));
        assert!(close(doc.scale(), MIN_ZOOM), "tiny window");
        let _ = doc.set_viewport(Size::new(20_000.0, 600.0));
        assert!(close(doc.scale(), MAX_ZOOM), "huge window");
        assert_eq!(doc.set_viewport(Size::new(0.0, 600.0)), None, "ignored");

        let mut empty = PdfDoc::loading("empty.pdf".into());
        empty.opened(Vec::new());
        assert!(close(empty.scale(), 1.0));
        assert_eq!(empty.go_to(0), None);
        assert_eq!(empty.visible_pages(), 0..0);
        assert_eq!(empty.wanted_renders(), vec![]);
    }

    #[test]
    fn resizing_refits_and_keeps_the_place() {
        let mut doc = ready(10, Size::new(800.0, 600.0));
        let target = doc.go_to(4).unwrap();
        doc.scrolled(target + 50.0);
        let offset = doc
            .set_viewport(Size::new(1200.0, 600.0))
            .expect("fit width changes the layout");
        assert_eq!(doc.current_page(), 4);
        let page = doc.page_size(4).height;
        assert!(offset > doc.page_top(4) - PAGE_GAP && offset < doc.page_top(4) + page);

        // A height-only change keeps the zoom; nothing to scroll.
        assert_eq!(doc.set_viewport(Size::new(1200.0, 900.0)), None);
        // So does any resize at a fixed zoom.
        let _ = doc.zoom_in();
        assert_eq!(doc.set_viewport(Size::new(900.0, 900.0)), None);
    }

    #[test]
    fn navigation_moves_between_pages() {
        let mut doc = ready(5, Size::new(800.0, 600.0));
        let offset = doc.next_page().unwrap();
        assert_eq!(doc.current_page(), 1);
        assert!(close(offset, doc.page_top(1) - PAGE_GAP));
        assert!(close(doc.scroll_y(), offset));

        // The scroll event that follows keeps the page.
        doc.scrolled(offset);
        assert_eq!(doc.current_page(), 1);

        assert!(doc.previous_page().is_some());
        assert_eq!(doc.current_page(), 0);
        assert_eq!(doc.previous_page(), Some(0.0), "stays on the first page");
        assert_eq!(doc.current_page(), 0);

        let _ = doc.last_page();
        assert_eq!(doc.current_page(), 4);
        assert_eq!(doc.page_label(), "Page 5 of 5");
        let _ = doc.next_page();
        assert_eq!(doc.current_page(), 4, "stays on the last page");
        let _ = doc.first_page();
        assert_eq!(doc.current_page(), 0);
    }

    #[test]
    fn scrolling_by_a_step_stays_within_the_content() {
        let mut loading = PdfDoc::loading("a.pdf".into());
        assert_eq!(loading.scroll_by(10.0), None, "nothing to scroll yet");

        let mut doc = ready(3, Size::new(800.0, 600.0));
        assert_eq!(doc.scroll_by(-10.0), None, "already at the top");
        assert_eq!(doc.scroll_by(48.0), Some(48.0));
        assert!(close(doc.scroll_y(), 48.0));
        assert_eq!(doc.current_page(), 0);

        // Down into the second page moves the page indicator.
        let into_second = doc.page_top(1) + 10.0 - doc.scroll_y();
        let offset = doc.scroll_by(into_second).unwrap();
        assert!(close(offset, doc.page_top(1) + 10.0));
        assert_eq!(doc.current_page(), 1);
        doc.scrolled(offset);
        assert_eq!(doc.current_page(), 1, "the view's echo keeps the page");

        // Clamped at the bottom, where the last page is current.
        let max = doc.content_height() - 600.0;
        assert!(close(doc.scroll_by(1.0e6).unwrap(), max));
        assert_eq!(doc.current_page(), 2);
        assert_eq!(doc.scroll_by(48.0), None, "already at the bottom");
        assert!(close(doc.scroll_by(-48.0).unwrap(), max - 48.0));
    }

    #[test]
    fn the_last_pages_can_be_current_even_if_they_cannot_reach_the_top() {
        // Small pages: the last two fit in the viewport together.
        let mut doc = ready(4, Size::new(800.0, 600.0));
        while doc.scale() > 0.34 {
            let _ = doc.zoom_out();
        }
        let max = doc.content_height() - 600.0;
        assert!(max > 0.0);

        let offset = doc.last_page().unwrap();
        assert!(close(offset, max), "clamped to the bottom");
        doc.scrolled(offset);
        assert_eq!(doc.current_page(), 3);

        // Scrolled to the bottom by hand: the last page counts as current.
        let _ = doc.first_page();
        doc.scrolled(0.0);
        doc.scrolled(max);
        assert_eq!(doc.current_page(), 3);
    }

    #[test]
    fn scrolling_by_hand_updates_the_current_page() {
        let mut doc = ready(5, Size::new(800.0, 600.0));
        doc.scrolled(doc.page_top(2) + 10.0);
        assert_eq!(doc.current_page(), 2);
        // The gap above a page belongs to that page.
        doc.scrolled(doc.page_top(3) - PAGE_GAP / 2.0);
        assert_eq!(doc.current_page(), 3);
        doc.scrolled(0.0);
        assert_eq!(doc.current_page(), 0);
    }

    #[test]
    fn a_different_scroll_after_navigation_wins() {
        let mut doc = ready(5, Size::new(800.0, 600.0));
        let _ = doc.go_to(3);
        doc.scrolled(doc.page_top(1));
        assert_eq!(doc.current_page(), 1);
    }

    #[test]
    fn zoom_steps_up_and_down_from_fit_width() {
        let mut doc = ready(3, Size::new(800.0, 600.0));
        let fit = doc.scale();
        assert!(doc.zoom_in().is_some());
        let Zoom::Scale(scale) = doc.zoom() else {
            panic!("fixed zoom expected")
        };
        assert!(scale > fit);
        assert!(ZOOM_STEPS.contains(&scale));

        let _ = doc.fit_width();
        assert!(doc.zoom_out().is_some());
        assert!(doc.scale() < fit);

        // Saturates at both ends.
        while doc.zoom_in().is_some() {}
        assert!(close(doc.scale(), MAX_ZOOM));
        assert_eq!(doc.zoom_label(), "500%");
        while doc.zoom_out().is_some() {}
        assert!(close(doc.scale(), MIN_ZOOM));
        assert_eq!(doc.zoom_label(), "25%");

        // Fit width again restores the original layout.
        assert!(doc.fit_width().is_some());
        assert!(close(doc.scale(), fit));
        assert_eq!(doc.fit_width(), None, "already fitted");
    }

    #[test]
    fn typed_zoom_percentages_are_parsed_and_clamped() {
        for (text, expected) in [
            ("150", Some(150)),
            ("150%", Some(150)),
            (" 150 ", Some(150)),
            ("\t150 % ", Some(150)),
            ("0150", Some(150)),
            ("9999", Some(500)),
            ("500", Some(500)),
            ("501", Some(500)),
            ("25", Some(25)),
            ("3", Some(25)),
            ("0", Some(25)),
            ("4294967295", Some(500)),
            ("4294967296", None),
            ("1234567890123456789012345678901234567890", None),
            ("", None),
            ("   ", None),
            ("%", None),
            ("abc", None),
            ("15a", None),
            ("1 50", None),
            ("+150", None),
            ("-150", None),
            ("150%%", None),
            ("%150", None),
            ("1.5", None),
            ("١٥٠", None),
        ] {
            assert_eq!(parse_zoom_percent(text), expected, "{text:?}");
        }
    }

    #[test]
    fn typed_zoom_applies_a_fixed_scale_and_rerenders() {
        let mut doc = ready(3, Size::new(1000.0, 700.0));
        let _ = render_all(&mut doc);
        assert_eq!(doc.zoom(), Zoom::FitWidth);
        assert_eq!(doc.zoom_draft(), None);

        assert!(doc.edit_zoom());
        let fitted = doc.zoom_percent();
        assert_eq!(doc.zoom_draft(), Some(fitted.to_string().as_str()));
        doc.set_zoom_draft("150".into());
        assert_eq!(doc.zoom_draft(), Some("150"));
        let generation = doc.generation();
        assert!(doc.submit_zoom().is_some());
        assert_eq!(doc.zoom(), Zoom::Scale(1.5));
        assert_eq!(doc.zoom_percent(), 150);
        assert_eq!(doc.zoom_label(), "150%");
        assert_eq!(doc.zoom_draft(), None);
        assert_eq!(doc.generation(), generation + 1);
        assert!(!doc.wanted_renders().is_empty(), "pages re-render");

        // Clamped both ways.
        for (text, percent) in [("9999", 500), ("3", 25), (" 120% ", 120)] {
            assert!(doc.edit_zoom());
            doc.set_zoom_draft(text.into());
            let _ = doc.submit_zoom();
            assert_eq!(doc.zoom_percent(), percent, "{text:?}");
            assert_eq!(doc.zoom_draft(), None);
        }
    }

    #[test]
    fn invalid_or_cancelled_typed_zoom_changes_nothing() {
        let mut doc = ready(3, Size::new(1000.0, 700.0));
        let generation = doc.generation();
        let long = "9".repeat(40);
        for text in ["abc", "", "  ", long.as_str(), "12x"] {
            assert!(doc.edit_zoom());
            doc.set_zoom_draft(text.into());
            assert_eq!(doc.submit_zoom(), None, "{text:?}");
            assert_eq!(doc.zoom(), Zoom::FitWidth, "{text:?}");
            assert_eq!(doc.zoom_draft(), None, "{text:?}");
        }
        assert_eq!(doc.generation(), generation);

        assert!(doc.edit_zoom());
        doc.set_zoom_draft("300".into());
        doc.cancel_zoom_edit();
        assert_eq!(doc.zoom_draft(), None);
        assert_eq!(doc.submit_zoom(), None, "nothing to apply");
        // A late edit after cancelling does not start a draft.
        doc.set_zoom_draft("300".into());
        assert_eq!(doc.zoom_draft(), None);
        assert_eq!(doc.zoom(), Zoom::FitWidth);
        assert_eq!(doc.generation(), generation);
    }

    #[test]
    fn typing_the_fitted_zoom_leaves_fit_width() {
        let mut doc = ready(1, Size::new(1000.0, 700.0));
        assert!(doc.edit_zoom());
        let percent = doc.zoom_percent();
        let _ = doc.submit_zoom();
        assert!(matches!(doc.zoom(), Zoom::Scale(_)));
        assert_eq!(doc.zoom_percent(), percent);
    }

    #[test]
    fn other_zoom_changes_drop_the_draft() {
        let mut doc = ready(3, Size::new(1000.0, 700.0));
        let actions: [fn(&mut PdfDoc) -> Option<f32>; 3] =
            [PdfDoc::zoom_in, PdfDoc::zoom_out, PdfDoc::fit_width];
        for action in actions {
            assert!(doc.edit_zoom());
            doc.set_zoom_draft("4".into());
            let _ = action(&mut doc);
            assert_eq!(doc.zoom_draft(), None);
        }

        // Even when the zoom cannot step any further.
        let _ = doc.zoom_in();
        while doc.zoom_in().is_some() {}
        assert!(doc.edit_zoom());
        assert_eq!(doc.zoom_in(), None);
        assert_eq!(doc.zoom_draft(), None);

        // Fit width follows a resize: the draft goes with the old zoom.
        let _ = doc.fit_width();
        assert!(doc.edit_zoom());
        assert!(doc.set_viewport(Size::new(800.0, 700.0)).is_some());
        assert_eq!(doc.zoom_draft(), None);

        // A resize that keeps the zoom keeps the draft.
        assert!(doc.edit_zoom());
        doc.set_zoom_draft("2".into());
        assert_eq!(doc.set_viewport(Size::new(800.0, 500.0)), None);
        assert_eq!(doc.zoom_draft(), Some("2"));
        let _ = doc.zoom_in();
        assert!(doc.edit_zoom());
        doc.set_zoom_draft("2".into());
        let _ = doc.set_viewport(Size::new(1200.0, 900.0));
        assert_eq!(doc.zoom_draft(), Some("2"), "a fixed zoom ignores resizes");
    }

    #[test]
    fn zoom_cannot_be_typed_before_the_document_is_open() {
        let mut doc = PdfDoc::loading("a.pdf".into());
        assert!(!doc.edit_zoom());
        assert_eq!(doc.zoom_draft(), None);
        doc.opened(Vec::new());
        assert!(!doc.edit_zoom(), "no pages, no zoom controls");
    }

    #[test]
    fn zoom_keeps_the_current_page_in_view() {
        let mut doc = ready(10, Size::new(800.0, 600.0));
        let _ = doc.go_to(6);
        let offset = doc.zoom_in().unwrap();
        assert_eq!(doc.current_page(), 6);
        assert!(close(offset, doc.page_top(6) - PAGE_GAP), "{offset}");
        doc.scrolled(offset);
        assert_eq!(doc.current_page(), 6);
    }

    #[test]
    fn renders_cover_the_viewport_first_then_nearby_pages() {
        let mut doc = ready(20, Size::new(800.0, 600.0));
        let requests = doc.wanted_renders();
        assert_ne!(requests.len(), 0);
        assert_eq!(requests[0].page, 0, "visible page first");
        assert_eq!(requests[0].doc, doc.id());
        assert!(doc.is_rendering(0));
        let pages: Vec<usize> = requests.iter().map(|r| r.page).collect();
        assert_eq!(pages, doc.nearby_pages().collect::<Vec<_>>());
        assert!(pages.len() < 20, "not every page up front");

        // Asking again repeats nothing.
        assert_eq!(doc.wanted_renders(), vec![]);

        let (width, height) = doc.render_size(0);
        assert_eq!((requests[0].width, requests[0].height), (width, height));
        let size = doc.page_size(0);
        assert_eq!(width, size.width.round() as u32);
        assert_eq!(height, size.height.round() as u32);
    }

    #[test]
    fn scrolling_requests_the_newly_visible_pages() {
        let mut doc = ready(30, Size::new(800.0, 600.0));
        render_all(&mut doc);
        let far = doc.page_top(20);
        doc.scrolled(far);
        let requests = doc.wanted_renders();
        assert_eq!(requests[0].page, 20);
        assert!(
            requests
                .iter()
                .all(|r| doc.nearby_pages().contains(&r.page))
        );
    }

    #[test]
    fn rendered_pages_are_cached_and_not_requested_again() {
        let mut doc = ready(3, Size::new(800.0, 600.0));
        assert!(render_all(&mut doc) > 0);
        assert!(doc.image(0).is_some());
        assert!(!doc.is_rendering(0));
        assert_eq!(render_all(&mut doc), 0);
    }

    #[test]
    fn zooming_rerenders_and_ignores_stale_results() {
        let mut doc = ready(3, Size::new(800.0, 600.0));
        render_all(&mut doc);
        let old_image = doc.image(0).cloned().unwrap();

        let in_flight = doc.wanted_renders();
        assert_eq!(in_flight.len(), 0);
        let before = doc.generation();
        let ticket = doc.ticket();
        let _ = doc.zoom_in();
        assert_eq!(doc.generation(), before + 1);
        assert!(!ticket.is_current(), "queued renders are skipped");

        // The old image stays until the new one arrives.
        assert_eq!(doc.image(0), Some(&old_image));
        let requests = doc.wanted_renders();
        assert_eq!(requests[0].page, 0);
        assert!(requests[0].width > old_image.width);

        // A result from before the zoom is ignored.
        assert!(!doc.rendered(0, before, Ok(image(1, 1))));
        assert_eq!(doc.image(0), Some(&old_image));
        assert!(doc.is_rendering(0));

        let request = requests[0];
        assert!(doc.rendered(
            0,
            doc.generation(),
            Ok(image(request.width, request.height))
        ));
        assert_eq!(doc.image(0).unwrap().width, request.width);
    }

    #[test]
    fn render_failures_are_kept_until_the_next_zoom() {
        let mut doc = ready(2, Size::new(800.0, 600.0));
        let requests = doc.wanted_renders();
        let generation = doc.generation();
        assert!(doc.rendered(0, generation, Err(PdfError::Render("bad".into()))));
        assert_eq!(doc.page_error(0), Some(&PdfError::Render("bad".into())));
        // Not retried at the same zoom...
        assert_eq!(doc.wanted_renders().len(), 0);

        // ...a cancelled render is retried, though.
        assert!(doc.rendered(requests[1].page, generation, Err(PdfError::Cancelled)));
        assert_eq!(doc.wanted_renders().len(), 1);

        // ...and everything is retried at a new zoom.
        let _ = doc.zoom_in();
        assert_eq!(doc.page_error(0), None);
        assert_ne!(doc.wanted_renders().len(), 0);

        // Results for pages that do not exist are ignored.
        assert!(!doc.rendered(99, doc.generation(), Ok(image(1, 1))));
    }

    #[test]
    fn scale_factor_sharpens_renders() {
        let mut doc = ready(2, Size::new(800.0, 600.0));
        let (width, _) = doc.render_size(0);
        let generation = doc.generation();
        doc.set_scale_factor(2.0);
        assert_eq!(doc.generation(), generation + 1);
        assert!(close(doc.scale_factor(), 2.0));
        assert_eq!(doc.render_size(0).0, width * 2);

        // Same, zero and nonsense factors change nothing.
        for factor in [2.0, 0.0, -1.0, f32::NAN] {
            doc.set_scale_factor(factor);
        }
        assert_eq!(doc.generation(), generation + 1);
    }

    #[test]
    fn huge_renders_are_capped() {
        let mut doc = PdfDoc::loading("poster.pdf".into());
        doc.opened(vec![PageSize::new(5000.0, 5000.0)]);
        let _ = doc.zoom_in();
        doc.set_scale_factor(2.0);
        let (width, height) = doc.render_size(0);
        assert!(width as f32 * height as f32 <= MAX_PAGE_PIXELS * 1.001);
        assert_eq!(width, height);

        let mut strip = PdfDoc::loading("strip.pdf".into());
        strip.opened(vec![PageSize::new(100.0, 20_000.0)]);
        let (width, height) = strip.render_size(0);
        assert!(height as f32 <= MAX_PAGE_SIDE);
        assert!(width >= 1);
    }

    #[test]
    fn the_cache_stays_within_its_budget() {
        // Big pages so a handful exceeds the budget: 4096 x 4096 x 4 = 64 MiB.
        let mut doc = PdfDoc::loading("big.pdf".into());
        let _ = doc.set_viewport(Size::new(800.0, 600.0));
        doc.opened(vec![LETTER; 40]);
        let huge = || image(4096, 4096);
        for page in 0..6 {
            assert!(doc.rendered(page, 0, Ok(huge())));
        }
        assert_eq!(doc.cached_pages(), 4, "budget holds four");
        assert!(doc.image(0).is_some(), "nearby pages are kept");

        // Far away now: the old pages go first.
        let far = doc.page_top(30);
        doc.scrolled(far);
        assert!(doc.rendered(30, 0, Ok(huge())));
        assert!(doc.image(30).is_some());
        assert!(doc.image(0).is_none(), "farthest page evicted");
        assert!(doc.cached_pages() <= 4);
    }

    #[test]
    fn dropping_the_document_cancels_its_renders() {
        let doc = ready(1, Size::new(800.0, 600.0));
        let ticket = doc.ticket();
        assert!(ticket.is_current());
        drop(doc);
        assert!(!ticket.is_current());
    }
}
