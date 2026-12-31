import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fraction, updateText, type UpdateInfo } from '../src/lib/updates.ts';

const found: UpdateInfo = {
  version: '0.2.0',
  can_install: true,
  needs_password: false,
  blocked: null,
};

test('says nothing before the first check', () => {
  assert.equal(updateText(null, false), '');
});

test('says when there is nothing newer', () => {
  assert.equal(updateText({ ...found, version: null }, false), 'IronDrive is up to date.');
});

test('warns about the password prompt for packages', () => {
  assert.match(updateText({ ...found, needs_password: true }, false), /password/);
  assert.doesNotMatch(updateText(found, false), /password/);
});

test('explains why a copy cannot update itself', () => {
  const text = updateText({ ...found, can_install: false, blocked: 'Use your app store.' }, false);
  assert.equal(text, 'Version 0.2.0 is available. Use your app store.');
});

test('progress is unknown without a size and never over 1', () => {
  assert.equal(fraction(10, null), undefined);
  assert.equal(fraction(5, 10), 0.5);
  assert.equal(fraction(11, 10), 1);
});
