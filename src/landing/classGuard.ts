import type { Page } from '@playwright/test';

// Every class used inside an `inert` subtree (the decorative mocks) must appear in a selector of a loaded
// stylesheet, read through the CSS object model, so renaming an app class a mock depends on fails the suite.
export function unknownInertClasses(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const known = new Set<string>();
    const collect = (rules: CSSRuleList) => {
      for (const rule of Array.from(rules)) {
        if (rule instanceof CSSStyleRule)
          for (const selector of rule.selectorText.split(/,(?![^(]*\))/))
            // A landing scope followed by a combinator (`.pw .workspace`) only restyles app markup; it defines nothing.
            if (!/^\s*\.(pw|landing)\b\S*\s/.test(selector))
              for (const [, name] of selector.matchAll(/\.(-?[_a-zA-Z][\w-]*)/g)) known.add(name);
        if ('cssRules' in rule) collect((rule as CSSGroupingRule).cssRules);
      }
    };
    for (const sheet of Array.from(document.styleSheets)) collect(sheet.cssRules);
    const used = Array.from(document.querySelectorAll('[inert], [inert] *')).flatMap((element) =>
      Array.from(element.classList),
    );
    return [...new Set(used)].filter((name) => !known.has(name)).sort();
  });
}
