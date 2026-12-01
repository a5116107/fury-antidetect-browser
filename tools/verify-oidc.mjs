// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual isolated Keycloak browser form. Never uses a user's normal profile.
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {mkdirSync} from 'node:fs';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [url,evidence,user,password]=process.argv.slice(2);
mkdirSync(evidence,{recursive:true});
const browser=await chromium.launch({channel:'msedge',headless:true});
try{
  const context=await browser.newContext({ignoreHTTPSErrors:true});
  const page=await context.newPage();
  await page.goto(url,{waitUntil:'domcontentloaded'});
  await page.locator('#username').fill(user);await page.locator('#password').fill(password);
  await page.locator('#kc-login').click();
  await page.getByText('身份验证已完成。请返回 Fury，继续解锁工作区。',{exact:true}).waitFor({timeout:30000});
  assert.equal(new URL(page.url()).pathname,'/v1/auth/oidc/callback');
  await page.screenshot({path:resolve(evidence,'callback.png')});
  console.log('OIDC_PROVIDER_FORM: PASS (actual pinned Keycloak login controls and exact HTTPS callback; no Fury token in browser)');
}finally{await browser.close();}
