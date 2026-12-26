  // Which machine added, edited, moved or deleted what (/api/activity). Read
  // when the section opens; a line leads to the folder as it was just before.
  async function activity() {
    const line = $('st-activity-said');
    const done = busy(line);
    try {
      const reply = await api('POST', '/api/activity', {
        days: $('st-activity-days').value,
        folder: $('st-activity-folder').value.trim(),
        utc: String(-new Date().getTimezoneOffset() * 60)
      });
      showActivity(reply);
      line.textContent = reply.more ? t('and {n} lines more: name a folder, or fewer days.').replace('{n}', reply.more) : '';
    } catch (e) {
      line.textContent = e.message;
    } finally { done(); }
  }
  function showActivity(reply) {
    const list = $('st-activity-list');
    const did = { added: N('{n} added'), edited: N('{n} edited'), moved: N('{n} moved'),
      trashed: N('{n} in the trash'), restored: N('{n} back from the trash'), deleted: N('{n} deleted for good') };
    list.replaceChildren();
    let day = '';
    reply.rows.forEach(function (row) {
      const at = new Date(row.at * 1000);
      const its = at.toLocaleDateString(document.documentElement.lang || 'en', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
      if (its !== day) {
        day = its;
        const heading = document.createElement('li');
        heading.className = 'day';
        heading.textContent = day;
        list.append(heading);
      }
      const item = document.createElement('li');
      const what = document.createElement('strong');
      what.textContent = [row.here ? t('this machine') : row.machine, t(did[row.did]).replace('{n}', row.count)].join(' \u00b7 ');
      const where = document.createElement('span');
      const others = row.count - row.names.length;
      where.textContent = [at.toLocaleTimeString([], { timeStyle: 'short' }), sized(row.size), row.folder || t('at the top'),
        row.names.join(', ') + (others > 0 ? ' ' + t('and {n} more').replace('{n}', others) : ''),
        row.from ? t('it was {name}').replace('{name}', row.from) : ''].filter(Boolean).join(' \u00b7 ');
      item.append(what, document.createElement('br'), where);
      if (row.did !== 'added' && row.did !== 'restored') {
        const back = document.createElement('button');
        back.type = 'button';
        back.textContent = row.all_in ? t('As it was before…') : t('The whole account as it was before…');
        back.addEventListener('click', function () { rewindTo(row.first - 1, row.all_in); });
        item.append(document.createElement('br'), back);
      }
      list.append(item);
    });
    if (!reply.rows.length) {
      const none = document.createElement('li');
      none.textContent = t('Nothing changed in that time.');
      list.append(none);
    }
  }
