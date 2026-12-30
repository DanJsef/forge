import { readdirSync, readFileSync } from 'node:fs';

const process = (globalThis as typeof globalThis & { process: { cwd(): string } }).process;
const root = process.cwd();

// Unmigrated sheets; each module ticket deletes its entry when its sheet holds only token values.
const exempt: string[] = [];

const featureSheets = readdirSync(`${root}/src`, { recursive: true, encoding: 'utf8' })
  .filter((path) => path.endsWith('.css') && !path.startsWith('design/'))
  .map((path) => `src/${path}`)
  .sort();

const namedColours =
  'aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen'.split(
    ' ',
  );

type Rule = { selector: string; declarations: [property: string, value: string][] };

// Innermost blocks only, so rules nested in @media and @keyframes are read like top-level ones.
function rules(css: string): Rule[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '').replace(/url\([^)]*\)|'[^']*'|"[^"]*"/g, '""');
  return [...text.matchAll(/([^{}]*)\{([^{}]*)\}/g)].map(([, selector, body]) => ({
    selector: selector.trim(),
    declarations: body
      .split(';')
      .map((declaration) => declaration.split(/:(.*)/s))
      .filter((parts) => parts.length > 1)
      .map(([property, value]) => [property.trim().toLowerCase(), value.replace('!important', '').trim()]),
  }));
}

const tokenOnly = /^(var\(--[a-z0-9-]+\)|0|none|inherit)$/;

function literals(path: string, css = readFileSync(`${root}/${path}`, 'utf8')): string[] {
  return rules(css).flatMap(({ selector, declarations }) =>
    declarations
      .filter(([property, value]) => {
        const words = value.replace(/var\([^)]*\)/g, '').match(/(?<![\w-])[a-z]+(?![\w(-])/gi) ?? [];
        const colour =
          /#[0-9a-f]{3,8}\b|\b(rgba?|hsla?)\(/i.test(value) ||
          words.some((word) => namedColours.includes(word.toLowerCase()));
        const sized = property === 'font-size' || property.endsWith('radius') || property === 'box-shadow';
        // A unit marks the size; a bare number is a weight or line height.
        const fontShorthand = property === 'font' && /\d[a-z%]/i.test(value.replace(/var\([^)]*\)/g, ''));
        return colour || fontShorthand || (sized && !tokenOnly.test(value));
      })
      .map(([property, value]) => `${path}: ${selector} { ${property}: ${value} }`),
  );
}

// Splits on a separator outside parentheses, so :is(a, b) stays whole.
function splitTopLevel(text: string, separator: RegExp): string[] {
  const parts = [''];
  let depth = 0;
  for (const char of text) {
    depth += char === '(' ? 1 : char === ')' ? -1 : 0;
    if (depth === 0 && separator.test(char)) parts.push('');
    else parts[parts.length - 1] += char;
  }
  return parts.map((part) => part.trim()).filter(Boolean);
}

const sharedClasses = new Set(
  [
    ...readFileSync(`${root}/src/design/components.css`, 'utf8')
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/url\([^)]*\)/g, '')
      .matchAll(/\.([a-z][a-z0-9-]*)/g),
  ].map((match) => match[1]),
);
const layout =
  /^(display|order|gap|row-gap|column-gap|margin.*|flex.*|grid.*|align-.*|justify-.*|place-.*|(min-|max-)?width)$/;

// A feature sheet may place a shared component but never restyle it.
function sharedClassDefinitions(path: string): string[] {
  return rules(readFileSync(`${root}/${path}`, 'utf8')).flatMap(({ selector, declarations }) =>
    splitTopLevel(selector, /,/)
      .filter((single) => {
        const subject = splitTopLevel(single, /[\s>+~]/).at(-1) ?? '';
        const classes = subject.replace(/\([^)]*\)/g, '').match(/\.[a-z][a-z0-9-]*/g) ?? [];
        return classes.some((name) => sharedClasses.has(name.slice(1)));
      })
      .flatMap((single) =>
        declarations
          .filter(([property]) => !layout.test(property))
          .map(([property]) => `${path}: ${single} { ${property} }`),
      ),
  );
}

test('feature stylesheets take colour, font size, radius and shadow only from tokens', () => {
  expect(featureSheets.filter((path) => !exempt.includes(path)).flatMap((path) => literals(path))).toEqual([]);
});

test('the font shorthand counts as a font size', () => {
  expect(literals('sample.css', '.a { font: 12px/1.5 ui-monospace, monospace; }')).toHaveLength(1);
  expect(literals('sample.css', '.a { font: 600 var(--type-meta)/1.5 var(--font-mono); }')).toEqual([]);
});

test.each(exempt)('%s still needs its exemption', (path) => {
  expect(literals(path).length).toBeGreaterThan(0);
});

// A rule keeping text on one line must clip it, or say beside the rule why its text stays short.
function unguardedNowrap(path: string, css = readFileSync(`${root}/${path}`, 'utf8')): string[] {
  // The exemption comment sits directly before its rule.
  const exempted = css.replace(/\/\*\s*nowrap:[^*]+\*\/([^{}]*)\{/g, '$1{nowrap-exempt: 1;');
  return rules(exempted)
    .filter(({ declarations }) => {
      const value = (name: string) => declarations.find(([property]) => property === name)?.[1];
      return (
        value('white-space') === 'nowrap' &&
        !declarations.some(([property]) => property === 'nowrap-exempt') &&
        !value('text-overflow') &&
        !/^(hidden|clip|auto|scroll)$/.test(value('overflow-x') ?? value('overflow') ?? '')
      );
    })
    .map(({ selector }) => `${path}: ${selector}`);
}

test('single-line text in every stylesheet clips its overflow or carries a nowrap exemption', () => {
  expect(['src/design/components.css', ...featureSheets].flatMap((path) => unguardedNowrap(path))).toEqual([]);
});

test('the nowrap rule accepts overflow handling or an exemption beside the rule', () => {
  expect(unguardedNowrap('sample.css', '.a { white-space: nowrap; }')).toEqual(['sample.css: .a']);
  expect(
    unguardedNowrap('sample.css', '.a { white-space: nowrap; text-overflow: ellipsis; overflow: hidden; }'),
  ).toEqual([]);
  expect(unguardedNowrap('sample.css', '.a { white-space: nowrap; overflow-x: auto; }')).toEqual([]);
  expect(unguardedNowrap('sample.css', '/* nowrap: fixed label */\n.a { white-space: nowrap; }')).toEqual([]);
  expect(unguardedNowrap('sample.css', '/* nowrap: x */ .a { color: red; }\n.b { white-space: nowrap; }')).toEqual([
    'sample.css: .b',
  ]);
});

test('feature stylesheets never restyle a shared component class', () => {
  expect(featureSheets.flatMap(sharedClassDefinitions)).toEqual([]);
});

test('feature stylesheets reference only defined custom properties, and only landing sheets use landing tokens', () => {
  const appTokens = readFileSync(`${root}/src/design/tokens.css`, 'utf8');
  const landingTokens = readFileSync(`${root}/src/design/landing-tokens.css`, 'utf8');
  const undefinedProperties = featureSheets.flatMap((path) => {
    const css = readFileSync(`${root}/${path}`, 'utf8');
    const tokens = path.startsWith('src/landing/') ? `${appTokens}${landingTokens}` : appTokens;
    const defined = new Set([...`${tokens}${css}`.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1]));
    return [...css.matchAll(/var\((--[a-z0-9-]+)\)/g)]
      .map((match) => match[1])
      .filter((name) => !defined.has(name))
      .map((name) => `${path}: ${name}`);
  });
  expect(undefinedProperties).toEqual([]);
});

test('no :is() holds or follows a pseudo-element', () => {
  // :is() may not hold pseudo-elements; Chromium drops them and WebKit never matches.
  const sheets = readdirSync(`${root}/src`, { recursive: true, encoding: 'utf8' }).filter((path) =>
    path.endsWith('.css'),
  );
  for (const path of sheets) {
    expect(readFileSync(`${root}/src/${path}`, 'utf8')).not.toMatch(/:is\([^)]*::|::[\w-]+:is\(/);
  }
});
