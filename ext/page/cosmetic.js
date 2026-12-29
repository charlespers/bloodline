// CSP-safe cosmetic ad hiding + reversible one-click Reader strip mode.
// Applied via chrome.scripting.insertCSS (from sw-page.js) so even style-src 'none' pages get 0 CSP violations.

export const COSMETIC_CSS = `
.ad-banner,
.ad-slot,
.ad-unit,
.ad-container,
.sponsored-ad,
.promo-banner,
ins.adsbygoogle,
[data-ad-slot],
[data-testid="ad-banner"],
[id^="google_ads_iframe"],
iframe[src*="doubleclick.net"],
iframe[src*="googlesyndication.com"] {
  display: none !important;
}
`;

export const READER_STRIP_CSS = `
header:not(article header):not(main header),
nav,
aside,
footer,
[role="navigation"],
[role="banner"],
[role="contentinfo"],
[role="complementary"],
.cookie-banner,
.newsletter-box,
.share-buttons,
.related-posts,
.sidebar {
  display: none !important;
}
main, article {
  max-width: 72ch !important;
  margin-left: auto !important;
  margin-right: auto !important;
}
`;
