  // The account's exact duplicates (/api/duplicates). Read when the section
  // opens; a button puts copies in the account's trash: those of one file
  // (`keep`), or of every photo, film and recording.
  async function duplicates(remove) {
    const line = $('st-duplicates-said');
    const list = $('st-duplicates-list');
    const media = $('st-duplicates-media');
    const done = busy(line);
    let reply;
    try { reply = await api(remove ? 'POST' : 'GET', '/api/duplicates', remove); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    media.hidden = !reply.media.copies;
    media.textContent = t('Remove {count} copies of photos, films and recordings: {size}')
      .replace('{count}', reply.media.copies).replace('{size}', gigabytes(reply.media.freed));
    media.onclick = function () {
      if (window.confirm(t('The oldest of each stays. The others go to the trash of the account, where any machine restores them.'))) {
        duplicates({ stamp: reply.stamp });
      }
    };
    list.textContent = '';
    reply.groups.forEach(function (group) {
      const item = document.createElement('li');
      item.textContent = [group.keep, gigabytes(group.size)].concat(group.others.map(function (other) {
        return t('copy: {path}').replace('{path}', other);
      })).join(' \u00b7 ');
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Remove the copies');
      button.onclick = function () { duplicates({ stamp: reply.stamp, keep: group.keep }); };
      item.appendChild(document.createTextNode(' '));
      item.appendChild(button);
      list.appendChild(item);
    });
    const others = $('st-not-taken-list');
    const names = {
      forwarded: t('Received through a messaging application'),
      screenshots: t('Screenshots'),
      downloads: t('Downloads'),
    };
    others.textContent = '';
    (reply.notTaken || []).forEach(function (total) {
      const item = document.createElement('li');
      item.textContent = [names[total.origin] || total.origin,
        t('{count} files').replace('{count}', total.files), gigabytes(total.bytes)].join(' \u00b7 ');
      others.appendChild(item);
    });
    if (!others.childNodes.length) {
      const item = document.createElement('li');
      item.textContent = t('None: every file is from this account.');
      others.appendChild(item);
    }
    const bursts = $('st-bursts-list');
    bursts.textContent = '';
    (reply.bursts || []).forEach(function (burst) {
      const item = document.createElement('li');
      item.textContent = [burst.keep,
        t('{count} shots more').replace('{count}', burst.others.length), gigabytes(burst.freed)].join(' \u00b7 ');
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Keep this one only');
      button.onclick = function () {
        if (window.confirm(t('The other shots of this burst go to the trash of the account, where any machine restores them.'))) {
          duplicates({ stamp: reply.stamp, burst: burst.keep });
        }
      };
      item.appendChild(document.createTextNode(' '));
      item.appendChild(button);
      bursts.appendChild(item);
    });
    if (!bursts.childNodes.length) {
      const item = document.createElement('li');
      item.textContent = t('No burst of shots.');
      bursts.appendChild(item);
    }
    const gone = reply.removed;
    if (gone) {
      line.textContent = t('Copies in the trash: {count}, {size}. They leave every machine in {days} days, unless one restores them.')
        .replace('{count}', gone.copies).replace('{size}', gigabytes(gone.bytes)).replace('{days}', gone.days);
      if (gone.left) {
        line.textContent += ' ' + t('Copies left alone: {count}. The file to keep is not on this machine, or the path is too long.').replace('{count}', gone.left);
      }
      return;
    }
    line.textContent = reply.groups.length
      ? t('Removing the copies frees {size} on a machine that holds them all.').replace('{size}', gigabytes(reply.freed))
      : t('No file of this account has the content of another.');
  }
