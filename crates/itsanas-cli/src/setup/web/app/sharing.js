  // Folders shared with other accounts (/api/shared): given by name, offered
  // to this one, accepted or refused, and stopped. Read when the section
  // opens; each button says what it did.
  function sharedButton(item, label, form, said) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    button.onclick = function () { shared(form, said); };
    item.appendChild(document.createTextNode(' '));
    item.appendChild(button);
  }
  function sharedState(share) {
    switch (share.state) {
      case 'older': return t('their ITSaNAS is older and must be updated first; your files stay as they are');
      case 'waiting': return share.gives ? t('not accepted yet, or none of their machines was on')
        : t('none of their machines was on yet');
      case 'deletes': return t('{count} files deleted there at once wait for your yes').replace('{count}', share.deletes);
      case 'no_room': return t('no room for {file} ({size})').replace('{file}', share.no_room).replace('{size}', gigabytes(share.no_room_bytes));
      // What they received is theirs to say.
      case 'whole': return share.gives ? t('accepted: each of their machines takes what is new when it meets one of yours') : t('up to date');
      default: return share.absent ? t('on its way: {count} files were not on their machine met last, and come from one that has them').replace('{count}', share.absent) : t('on its way');
    }
  }
  // Whose account it is: the name is the coordinator's word, the code is not.
  function sharedCode(share) { return t('their code: {code}').replace('{code}', share.code); }
  function sharedRights(share) { return share.may_edit ? t('both may change it') : t('to read only'); }
  function showShared(reply) {
    const offers = $('st-shared-offers');
    offers.textContent = '';
    reply.offers.forEach(function (offer) {
      const item = holdingLine([t('{name} shares {folder} with you').replace('{name}', offer.name).replace('{folder}', offer.folder), sharedRights(offer), sharedCode(offer)]);
      sharedButton(item, t('Accept'), { action: 'accept', id: offer.id }, t('Accepted. The files come from the next round, in the folder Shared.'));
      sharedButton(item, t('Refuse'), { action: 'refuse', id: offer.id }, t('Refused. Nothing was copied.'));
      offers.appendChild(item);
    });
    $('st-shared-offered').hidden = !reply.offers.length;
    const list = $('st-shared-list');
    list.textContent = '';
    reply.shares.forEach(function (share) {
      const words = [share.folder, share.gives ? t('given to {name}').replace('{name}', share.name) : t('from {name}').replace('{name}', share.name),
        sharedRights(share), sharedState(share), sharedCode(share)];
      if (share.unheld) { words.push(t('{count} files there have a name this account cannot hold').replace('{count}', share.unheld)); }
      const item = holdingLine(words);
      if (share.state === 'deletes') {
        sharedButton(item, t('Put them in my trash'), { action: 'delete', id: share.id, count: share.deletes }, t('They go to your trash at the next round.'));
      }
      sharedButton(item, t('Stop sharing'), { action: 'stop', id: share.id }, t('Stopped. You both keep the files you have; they no longer move.'));
      list.appendChild(item);
    });
    list.appendChild(holdingLine([t('Your account’s code is {code}. Compare the codes with the person: a name can be somebody else’s.').replace('{code}', reply.code)]));
    if (!reply.shares.length) { list.appendChild(holdingLine([t('No folder is shared.')])); }
  }
  async function shared(form, said) {
    const line = $('st-shared-said');
    const done = busy(line);
    let reply;
    try { reply = await api(form ? 'POST' : 'GET', '/api/shared', form); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    showShared(reply);
    if (said) { line.textContent = said; }
  }
  function giveFolder() {
    shared({ action: 'give', folder: $('st-shared-folder').value, name: $('st-shared-name').value,
      rights: $('st-shared-read').checked ? 'read' : 'edit' },
      t('Offered. It is copied into their account once they accept.'));
  }
  function findShared() {
    shared({ action: 'from', name: $('st-shared-from').value },
      t('Their machines are asked at the next rounds. What they share shows here.'));
  }
