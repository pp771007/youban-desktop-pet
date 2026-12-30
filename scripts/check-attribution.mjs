#!/usr/bin/env node
/*
 * check-attribution.mjs —— PR 新增的提交、PR 標題和說明不能帶 Claude 的署名或工作階段連結。
 * 由 .github/workflows/attribution.yml 執行；本機：node scripts/check-attribution.mjs origin/main HEAD
 * 規則的測試：node --test scripts/check-attribution.test.mjs
 *
 * 只看 base..head 之間的提交：更早的歷史裡有 Claude-Session，不追究。
 * 只認署名的寫法，內文提到 Claude、CLAUDE.md 不算。
 */
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const TEXT_RULES = [
  [/^[^\p{L}\n]*[\w-]+-by\s*:.*(\bclaude\b|@anthropic\.com)/imu, 'Co-Authored-By 之類的 Claude 署名'],
  [/^[^\p{L}\n]*claude-session\s*:/imu, 'Claude-Session'],
  [/^[^\p{L}\n]*generated (with|by) \[?claude\b/imu, 'Generated with Claude'],
  [/claude\.ai\/code\/(session_\w|project\/\w)/i, 'Claude 工作階段或討論串的連結'],
];

export const textProblems = (text) => TEXT_RULES.filter(([re]) => re.test(text || '')).map(([, what]) => what);

export const isClaude = (name, email) =>
  /^claude(\[bot\]|\s+(code|opus|sonnet|haiku|fable)\b.*)?$/i.test(name.trim())
  || /@anthropic\.com$/i.test(email.trim())
  || /^(\d+\+)?claude(\[bot\])?@users\.noreply\.github\.com$/i.test(email.trim());

export function commitProblems({ author, authorEmail, committer, committerEmail, message }) {
  const problems = textProblems(message);
  if (isClaude(author, authorEmail)) problems.push(`作者是 ${author} <${authorEmail}>`);
  if (isClaude(committer, committerEmail)) problems.push(`提交者是 ${committer} <${committerEmail}>`);
  return problems;
}

function main() {
  const [base, head] = process.argv.slice(2);
  if (!base || !head) {
    console.error('用法：node scripts/check-attribution.mjs <base> <head>');
    process.exit(2);
  }
  // 查不到範圍時 git 會失敗、這裡跟著失敗，不會當成沒問題放行。
  const out = execFileSync('git', ['log', '-z', '--format=%H%x1f%an%x1f%ae%x1f%cn%x1f%ce%x1f%B', `${base}..${head}`],
    { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const commits = out.split('\0').filter(Boolean).map((record) => {
    const [sha, author, authorEmail, committer, committerEmail, ...message] = record.split('\x1f');
    return { sha, author, authorEmail, committer, committerEmail, message: message.join('\x1f') };
  });

  const found = commits.flatMap((c) => commitProblems(c).map((p) => `提交 ${c.sha.slice(0, 7)}：${p}`));
  for (const [where, text] of [['PR 標題', process.env.PR_TITLE], ['PR 說明', process.env.PR_BODY]]) {
    found.push(...textProblems(text).map((p) => `${where}：${p}`));
  }
  if (found.length) {
    console.error(`有 Claude 署名，不能合併：\n${found.map((f) => `- ${f}`).join('\n')}`);
    process.exit(1);
  }
  console.log(`看過 ${commits.length} 筆提交，沒有 Claude 署名`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
