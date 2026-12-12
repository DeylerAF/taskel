import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
  API_KEY_PATTERN,
  EFFORTS,
  MODEL_ID_PATTERN,
  MODEL_PROVIDERS,
  SUGGESTED_MODELS,
  effortFor,
  effortsFor,
  trainsOnContent,
} from './ai-models.ts';

// The rules the AI models panel shows before the server answers (docs/milestones/M6-assistant.md, "Model connections" and
// "Providers"). Run by `pnpm -C app test`, which scripts/gate.sh runs in the `app` part. The server keeps the same rules.

describe('the efforts a provider accepts', () => {
  test('Meta takes the first four efforts and not max', () => {
    assert.deepEqual(effortsFor('meta'), ['low', 'medium', 'high', 'xhigh']);
  });

  test('the Anthropic profile takes all five', () => {
    assert.deepEqual(effortsFor('anthropic'), EFFORTS);
  });

  test('Gemini takes low, medium and high', () => {
    assert.deepEqual(effortsFor('gemini'), ['low', 'medium', 'high']);
  });

  test('without a connection every effort is offered', () => {
    assert.deepEqual(effortsFor(null), EFFORTS);
  });

  test('a change of provider keeps an effort it takes and lowers one it does not to its highest', () => {
    assert.equal(effortFor('gemini', 'medium'), 'medium');
    assert.equal(effortFor('gemini', 'xhigh'), 'high');
    assert.equal(effortFor('gemini', 'max'), 'high');
    assert.equal(effortFor('meta', 'max'), 'xhigh');
    assert.equal(effortFor('anthropic', 'max'), 'max');
    assert.equal(effortFor(null, 'max'), 'max');
  });
});

describe('the models that train on the content', () => {
  test('a Meta model whose ID ends in -contributor trains on the content', () => {
    assert.equal(trainsOnContent('meta', 'muse-spark-1.3-contributor'), true);
  });

  test('a Meta model without the suffix does not train on the content', () => {
    assert.equal(trainsOnContent('meta', 'muse-ember-1.0'), false);
  });

  test('a Claude model never trains on the content, whatever its ID', () => {
    assert.equal(trainsOnContent('anthropic', 'claude-opus-5-5-contributor'), false);
  });

  test('every Gemini model trains on the content: the free tier does, and the tier is not in the ID', () => {
    for (const model of ['gemini-3.8-flash', 'gemini-3.5-flash-lite', 'gemini-3.1-flash-lite']) {
      assert.equal(trainsOnContent('gemini', model), true, model);
    }
  });

  test('without a connection the model is read as Meta, as the server reads it', () => {
    assert.equal(trainsOnContent(null, 'muse-spark-1.3-contributor'), true);
    assert.equal(trainsOnContent(null, 'claude-haiku-5-5'), false);
  });

  test('the suggestions mark exactly the Meta contributor model as training', () => {
    const marked = SUGGESTED_MODELS.meta.filter((model) => trainsOnContent('meta', model));
    assert.deepEqual(marked, ['muse-spark-1.3-contributor']);
    for (const model of SUGGESTED_MODELS.anthropic) {
      assert.equal(trainsOnContent('anthropic', model), false, model);
    }
  });

  test('the Gemini suggestions start with the model for tests with invented data, and all are marked', () => {
    assert.deepEqual(SUGGESTED_MODELS.gemini, ['gemini-3.8-flash', 'gemini-3.5-flash-lite']);
    for (const model of SUGGESTED_MODELS.gemini) {
      assert.equal(trainsOnContent('gemini', model), true, model);
    }
  });
});

describe('the model IDs the server accepts', () => {
  test('the suggested IDs are well formed', () => {
    for (const model of MODEL_PROVIDERS.flatMap((provider) => SUGGESTED_MODELS[provider])) {
      assert.match(model, MODEL_ID_PATTERN, model);
    }
  });

  test('an ID starts with a letter or a digit and holds the allowed marks only', () => {
    assert.match('claude-opus-5-5', MODEL_ID_PATTERN);
    assert.match('a:b_c.d-e', MODEL_ID_PATTERN);
    assert.doesNotMatch('-claude', MODEL_ID_PATTERN);
    assert.doesNotMatch('claude opus', MODEL_ID_PATTERN);
    assert.doesNotMatch('claude/opus', MODEL_ID_PATTERN);
  });

  test('an ID of 120 characters is accepted and one of 121 is not', () => {
    assert.match(`a${'b'.repeat(119)}`, MODEL_ID_PATTERN);
    assert.doesNotMatch(`a${'b'.repeat(120)}`, MODEL_ID_PATTERN);
  });
});

describe('the provider keys the server accepts', () => {
  test('a printable key of 8 to 512 characters without spaces is accepted', () => {
    assert.match('abcdefgh', API_KEY_PATTERN);
    assert.match(`k${'x'.repeat(510)}9`, API_KEY_PATTERN);
    assert.match('sk-test_key.123!', API_KEY_PATTERN);
  });

  test('a key shorter than 8 characters, longer than 512, or with a space is refused', () => {
    assert.doesNotMatch('abcdefg', API_KEY_PATTERN);
    assert.doesNotMatch('x'.repeat(513), API_KEY_PATTERN);
    assert.doesNotMatch('abcd efgh', API_KEY_PATTERN);
    assert.doesNotMatch('abcdefgh\n', API_KEY_PATTERN);
  });
});
