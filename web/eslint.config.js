// Layer rules from docs/design/06-web-client.md §1: features → core → lib.
import js from '@eslint/js';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

const REACT = ['react', 'react-dom', 'react-dom/*', 'react/*'];

/** Forbids `src/<layer>/**` from importing the given modules or folders. */
function layer(name, forbidden) {
  return {
    files: [`src/${name}/**/*.{ts,tsx}`],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          patterns: forbidden.map((group) => ({
            group: [group.includes('/') || REACT.includes(group) ? group : `**/${group}/**`],
            message: `src/${name} must not depend on ${group} (docs/design/06-web-client.md §1).`,
          })),
        },
      ],
    },
  };
}

export default tseslint.config(
  { ignores: ['dist/', 'dev-dist/', 'coverage/', 'src/core/crypto/wasm/'] },
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  tseslint.configs.stylisticTypeChecked,
  {
    languageOptions: {
      globals: globals.browser,
      parserOptions: { projectService: { allowDefaultProject: ['eslint.config.js'] } },
    },
    rules: {
      '@typescript-eslint/switch-exhaustiveness-check': 'error',
      '@typescript-eslint/consistent-type-imports': 'error',
      eqeqeq: 'error',
    },
  },
  { files: ['src/**/*.tsx'], ...reactHooks.configs.flat['recommended-latest'] },
  layer('core', [...REACT, 'features', 'ui', 'app', 'workers']),
  layer('lib', [...REACT, 'core', 'features', 'ui', 'app', 'workers']),
  layer('workers', [...REACT, 'features', 'ui', 'app']),
  layer('ui', ['core', 'features', 'app', 'workers']),
  layer('features', ['app', 'workers']),
  { files: ['eslint.config.js'], ...tseslint.configs.disableTypeChecked },
);
