// setup.sh: the database, the buckets with their rules, the queue, the website's project with its domain and DNS record, and
// the secrets. Safe to run again: what is there is left as it is. A dry run unless --apply.
import { join } from 'node:path';
import { API_SECRETS, arguments_, check, GENERATED, isMain, load, names, newSecret, renderAll, save, SETUP_NEEDS } from './config.mjs';
import { main, report, runner, Stop } from './run.mjs';

/** The database, the files bucket with its rules, and the queue; with `backups`, their bucket too. What is there stays. */
export function stores(tools, { n, folder, location = [], backups = true }) {
  const { apply, log } = tools;
  log('\nDatabase (D1)');
  if (!tools.databaseId(n.D1_NAME)) tools.wrangler(['d1', 'create', n.D1_NAME, ...location], { cwd: folder });

  log('\nFiles (R2)');
  const bucket = (name) => {
    if (apply && tools.wrangler(['r2', 'bucket', 'info', name], { cwd: folder, quiet: true, allowFail: true }).ok) return;
    tools.wrangler(['r2', 'bucket', 'create', name, ...location], { cwd: folder });
  };
  bucket(n.FILES_BUCKET);
  tools.wrangler(['r2', 'bucket', 'cors', 'set', n.FILES_BUCKET, '--file', join(folder, 'r2-cors.json'), '--force'], { cwd: folder });
  tools.wrangler(['r2', 'bucket', 'lifecycle', 'set', n.FILES_BUCKET, '--file', join(folder, 'r2-lifecycle.json'), '--force'], { cwd: folder });

  if (backups) {
    log('\nBackups (R2, a bucket of their own: copies cannot be deleted for 29 days, and go after 30)');
    bucket(n.BACKUP_BUCKET);
    tools.wrangler(['r2', 'bucket', 'lifecycle', 'set', n.BACKUP_BUCKET, '--file', join(folder, 'backup-lifecycle.json'), '--force'], { cwd: folder });
    tools.wrangler(['r2', 'bucket', 'lock', 'set', n.BACKUP_BUCKET, '--file', join(folder, 'backup-lock.json'), '--force'], { cwd: folder });
  }

  log('\nQueue');
  if (!apply || !tools.wrangler(['queues', 'info', n.QUEUE], { cwd: folder, quiet: true, allowFail: true }).ok) {
    tools.wrangler(['queues', 'create', n.QUEUE], { cwd: folder });
  }
}

export async function setup(argv, log = console.log) {
  const { environment, apply, envFile } = arguments_(argv);
  const values = load(envFile);
  const n = names(environment, values);
  const tools = runner({ apply, values, log });
  log(`Clipkit Cloud, ${environment}: ${apply ? 'setting up' : 'dry run (nothing is changed; add --apply)'}`);

  // What the Worker already holds need not be in the file, and must not be made anew.
  if (apply) tools.install('apps/api');
  const have = values.CLOUDFLARE_API_TOKEN ? tools.secretsOn(n.API_WORKER) : [];
  const state = check(values, environment, have);
  const complete = report(log, envFile, state);
  const ready = !state.problems.length && !state.missing.some((key) => SETUP_NEEDS.includes(key));
  const made = GENERATED.filter((key) => !values[key] && !have.includes(key));
  if (made.length) log(`\n${apply && ready ? 'Making' : 'Will make'} and keep in the env file: ${made.join(', ')}`);
  if (apply && !ready) return 1;
  if (apply && made.length) {
    for (const key of made) values[key] = newSecret();
    save(envFile, Object.fromEntries(made.map((key) => [key, values[key]])));
    log(`Saved. Put ${envFile} into your password manager: SIGNUP_HASH_SECRET must never change.`);
  }

  const folder = renderAll(environment, values);
  const location = values.LOCATION ? ['--location', values.LOCATION] : [];
  const account = values.CLOUDFLARE_ACCOUNT_ID || '<account>';

  stores(tools, { n, folder, location });

  log('\nWebsite (Pages), its domain and DNS record');
  const projects = `/accounts/${account}/pages/projects`;
  let project = await tools.api('GET', `${projects}/${n.PAGES_PROJECT}`, undefined, { allow: [404] });
  project ??= await tools.api('POST', projects, { name: n.PAGES_PROJECT, production_branch: 'main' });
  const domains = (await tools.api('GET', `${projects}/${n.PAGES_PROJECT}/domains`)) ?? [];
  if (!domains.some((domain) => domain.name === values.DOMAIN)) {
    await tools.api('POST', `${projects}/${n.PAGES_PROJECT}/domains`, { name: values.DOMAIN });
  }
  const zones = await tools.api('GET', `/zones?name=${encodeURIComponent(values.ZONE_NAME)}`);
  if (apply && !zones?.length) throw new Stop(`the zone ${values.ZONE_NAME} is not in this Cloudflare account (add the domain, point its nameservers)`);
  const zone = zones?.[0]?.id ?? '<zone id>';
  const records = (await tools.api('GET', `/zones/${zone}/dns_records?name=${encodeURIComponent(values.DOMAIN)}`)) ?? [];
  const target = project?.subdomain ?? `${n.PAGES_PROJECT}.pages.dev`;
  // Other records of the name (mail, verification texts) do not matter; an address record that is not ours does.
  const address = records.filter((record) => ['A', 'AAAA', 'CNAME'].includes(record.type));
  if (!address.length) {
    await tools.api('POST', `/zones/${zone}/dns_records`, { type: 'CNAME', name: values.DOMAIN, content: target, proxied: true });
  } else if (!address.some((record) => record.type === 'CNAME' && record.content === target && record.proxied)) {
    log(`  ! ${values.DOMAIN} already has another DNS record; make it a proxied CNAME to ${target} yourself (nothing was changed).`);
  }

  log('\nSecrets of the API');
  const set = API_SECRETS.filter((key) => values[key]);
  log(`  from the env file: ${set.join(', ') || 'none yet'}`);
  if (have.length) {
    // The Worker is there: put them up now. Before the first deploy, deploy.sh sends them along with the code.
    tools.wrangler(['secret', 'bulk', '--name', n.API_WORKER], {
      cwd: folder,
      input: JSON.stringify(Object.fromEntries(set.map((key) => [key, values[key]]))),
      show: `wrangler secret bulk --name ${n.API_WORKER}  (${set.length} values on standard input)`,
    });
  } else {
    log('  they go up with the first deploy.sh (--secrets-file)');
  }

  if (complete) log(`\nDone${apply ? '' : ' (dry run)'}. Next: ./deploy.sh ${environment}${apply ? ' --apply' : ''}`);
  else log(apply ? '\nSet up. deploy.sh still needs what is listed as missing above.' : '\nDry run done; fill in what is missing above.');
  return 0;
}

if (isMain(import.meta.url)) await main(() => setup(process.argv.slice(2)));
