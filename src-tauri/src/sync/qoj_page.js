expected => {
  if (location.origin !== 'https://qoj.ac') return null;
  if (/^(Just a moment|请稍候)/.test((document.title || '').trim()) || document.querySelector('#challenge-error-text, #challenge-stage, #cf-challenge-running')) {
    return { owner: '', html: '', challenge: true, login: false };
  }
  if (document.readyState !== 'complete') return null;
  if (location.pathname === '/login') return { owner: '', html: '', challenge: false, login: true };
  if (location.href !== expected) return null;
  const profile = document.querySelector('[role="tablist"] a.uoj-username[href*="/user/profile/"], .nav-pills a.uoj-username[href*="/user/profile/"]');
  const owner = profile?.pathname.split('/').pop() || '';
  if (!owner) return { owner: '', html: '', challenge: false, login: false };

  // Build fresh markup containing only the supported result fields and paths.
  const output = document.createElement('div');
  const add = (parent, tag, text = '') => {
    const element = document.createElement(tag);
    element.textContent = text;
    parent.appendChild(element);
    return element;
  };
  const copy = (from, to) => {
    for (const node of from.childNodes) {
      if (node.nodeType === Node.TEXT_NODE) to.append(node.textContent);
      else if (node.nodeType === Node.ELEMENT_NODE && !node.matches('script,style,form,input,button,select,textarea,[hidden]')) {
        if (node.matches('a[href]') && node.origin === location.origin && /^\/(contest|submission|problem|user\/profile)\//.test(node.pathname)) {
          add(to, 'a', node.innerText).setAttribute('href', node.pathname);
        } else copy(node, to);
      }
    }
  };
  if (location.pathname.startsWith('/submission/')) {
    const pre = document.querySelector('pre.sh_sourceCode');
    if (pre) {
      const block = add(output, 'pre');
      block.className = 'sh_sourceCode';
      const code = pre.querySelector('code') || pre;
      add(block, 'code', code.textContent).className = [...code.classList].find(c => /^sh_\w+$/.test(c)) || '';
    }
  } else if (location.pathname.includes('/problem/')) {
    const statement = document.querySelector('#problem-statement,.problem-statement,.uoj-problem-statement');
    if (statement) add(output, 'div', statement.innerText).className = 'problem-statement';
  } else {
    for (const table of document.querySelectorAll('table')) {
      const target = add(output, 'table');
      for (const row of table.rows) {
        const tr = add(target, 'tr');
        for (const cell of row.cells) copy(cell, add(tr, cell.localName));
      }
    }
    for (const link of document.querySelectorAll('a[href*="page="]')) {
      const page = new URL(link.href).searchParams.get('page');
      if (link.pathname === location.pathname && /^\d+$/.test(page)) add(output, 'a').setAttribute('href', '?page=' + page);
    }
    if (location.pathname.startsWith('/user/profile/')) {
      for (const h of document.querySelectorAll('h4')) {
        if (/^(Rating|积分)$/i.test(h.innerText.trim()) && h.nextElementSibling) {
          add(output, 'h4', 'Rating');
          add(output, 'span', h.nextElementSibling.innerText);
        }
      }
    }
  }
  return { owner, html: output.innerHTML, challenge: false, login: false };
}
