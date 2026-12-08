  // The account's exact duplicates (/api/duplicates). Read when the section
  // opens; nothing is removed from here.
  async function duplicates() {
    const line = $('st-duplicates-said');
    const list = $('st-duplicates-list');
    const done = busy(line);
    let reply;
    try { reply = await api('GET', '/api/duplicates'); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    list.textContent = '';
    reply.groups.forEach(function (group) {
      const item = document.createElement('li');
      item.textContent = [group.keep, gigabytes(group.size)].concat(group.others.map(function (other) {
        return t('copy: {path}').replace('{path}', other);
      })).join(' \u00b7 ');
      list.appendChild(item);
    });
    line.textContent = reply.groups.length
      ? t('Removing the copies frees {size} on a machine that holds them all.').replace('{size}', gigabytes(reply.freed))
      : t('No file of this account has the content of another.');
  }
