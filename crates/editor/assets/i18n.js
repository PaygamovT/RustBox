// Editor translations: tables come from /editor/locales/<code>.json (shared with the phone app,
// crates/protocol/locales). Missing keys fall back to English, then to the key itself.

let table = {};
let fallback = {};
let current = 'en';
let langs = [];
// texts of the widget catalogue in this language (catalogue_ru.json; the others see English)
let catalogue = null;

async function getJson(url) {
  const res = await fetch(url, { cache: 'no-store' });
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  return res.json();
}

/** [{code, name, rtl}] of the shipped languages (loaded by the first loadLang). */
export const languages = () => langs;
export const currentLang = () => current;

/** `auto` -> the browser language when we ship it, else English. */
export function resolveLang(code) {
  const known = new Set(langs.map((l) => l.code));
  if (code && code !== 'auto') return known.has(code) ? code : 'en';
  for (const tag of navigator.languages ?? [navigator.language ?? 'en']) {
    const base = String(tag).toLowerCase().split('-')[0];
    if (known.has(base)) return base;
  }
  return 'en';
}

export async function loadLang(code) {
  if (!langs.length) {
    try { langs = await getJson('/editor/locales/index.json'); } catch (e) { console.error('locales', e); }
    try { fallback = await getJson('/editor/locales/en.json'); } catch (e) { console.error('locale en', e); }
  }
  const l = resolveLang(code);
  try { table = l === 'en' ? fallback : await getJson(`/editor/locales/${l}.json`); } catch (e) { console.error(`locale ${l}`, e); table = fallback; }
  if (l !== 'ru') catalogue = null;
  else if (!catalogue) try { catalogue = await getJson('/editor/catalogue_ru.json'); } catch (e) { console.error('catalogue ru', e); }
  current = l;
  document.documentElement.lang = l;
  document.documentElement.dir = table._dir === 'rtl' ? 'rtl' : 'ltr';
  document.title = t('e.title');
  applyStatic();
  return l;
}

/** Translate `key`; `{name}` placeholders are filled from `args`. */
export function t(key, args) {
  let s = table[key] ?? fallback[key] ?? key;
  if (args) for (const [k, v] of Object.entries(args)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

const own = (group, key) => (catalogue && Object.hasOwn(catalogue[group], key) ? catalogue[group][key] : undefined);
/** `[name, description]` of a widget type, or undefined when the English texts apply (as below). */
export const widgetText = (type) => own('widgets', type);
export const labelText = (label) => own('labels', label);
/** `''` means: show no hint. */
export const hintText = (hint) => own('hints', hint);
export const choiceText = (type, option, value) => own('choices', `${type}.${option}=${value}`) ?? own('choices', value);

/** Fill every `data-i18n`, `data-i18n-title`, `data-i18n-placeholder` and `data-i18n-aria` element. */
export function applyStatic(root = document) {
  for (const el of root.querySelectorAll('[data-i18n]')) el.textContent = t(el.dataset.i18n);
  for (const el of root.querySelectorAll('[data-i18n-title]')) el.title = t(el.dataset.i18nTitle);
  for (const el of root.querySelectorAll('[data-i18n-placeholder]')) el.placeholder = t(el.dataset.i18nPlaceholder);
  for (const el of root.querySelectorAll('[data-i18n-aria]')) el.setAttribute('aria-label', t(el.dataset.i18nAria));
}
