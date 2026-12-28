import { parseArgs } from 'node:util';
import { ownStore } from './app-store.mjs';

export async function invite({ store, emails, groupName = 'Beta', listOnly }) {
  const { ask } = store;
  const app = await store.app();
  const group = await store.group(app, groupName);

  if (listOnly) {
    const testers = await ask('GET', `/v1/betaGroups/${group}/betaTesters?limit=200`);
    return { testers: (testers.data ?? []).map((one) => one.attributes?.email).filter(Boolean) };
  }

  const invited = [];
  for (const raw of emails) {
    const email = raw.trim();
    if (!email || !email.includes('@')) throw new Error(`"${raw}" doesn't look like an email address`);
    const existing = await ask(
      'GET',
      `/v1/betaTesters?filter[apps]=${encodeURIComponent(app)}&filter[email]=${encodeURIComponent(email)}`,
    );
    const tester = existing.data?.[0];
    if (tester) {
      await ask('POST', `/v1/betaGroups/${group}/relationships/betaTesters`, {
        data: [{ type: 'betaTesters', id: tester.id }],
      });
    } else {
      await ask('POST', '/v1/betaTesters', {
        data: {
          type: 'betaTesters',
          attributes: { email },
          relationships: {
            betaGroups: { data: [{ type: 'betaGroups', id: group }] },
          },
        },
      });
    }
    invited.push(email);
  }
  return { group: groupName, invited };
}

if (process.argv[1] === import.meta.filename) {
  try {
    const { values, positionals: emails } = parseArgs({
      options: { group: { type: 'string' }, list: { type: 'boolean' } },
      allowPositionals: true,
    });
    if (!values.list && emails.length === 0) {
      throw new Error('pass one or more emails, or --list: mise ios invite person@example.com');
    }
    const result = await invite({ store: ownStore(), emails, groupName: values.group, listOnly: values.list });
    if (values.list) {
      for (const email of result.testers) console.log(email);
    } else {
      for (const email of result.invited) console.log(`invited ${email} to ${result.group}`);
    }
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
