  // Files read back from the other machines (/api/proof): the last ones, or,
  // asked, a few more now.
  async function proof(go) {
    const line = $('st-proof');
    const button = $('st-proof-go');
    const done = go ? busy(line) : null;
    button.disabled = true;
    try {
      const reply = await api(go ? 'POST' : 'GET', '/api/proof');
      showProof(reply);
      showCompared(reply.compared);
    } catch (e) {
      line.textContent = e.message;
    } finally {
      button.disabled = false;
      if (done) { done(); }
    }
  }
  function showProof(reply) {
    const line = $('st-proof');
    const back = reply.whole + reply.part;
    if (!back && !reply.gone) {
      line.textContent = reply.tried
        ? t('No file could be read back from your other machines yet: none that holds them answered.')
        : t('Once a week, a few files are read back from your other machines, opened and compared.');
      return;
    }
    const all = !reply.gone && !reply.away && !reply.waiting;
    const words = [(!all
      ? t('Read back from other machines {when}: {n} files opened and the same.')
      : t('Read back from other machines {when}: {n} files opened and the same. They can be recovered.'))
      .replace('{when}', ago(reply.at)).replace('{n}', back)];
    if (reply.waiting) { words.push(t('{n} are on no other machine yet.').replace('{n}', reply.waiting)); }
    if (reply.away) { words.push(t('{n} are on machines that did not answer.').replace('{n}', reply.away)); }
    if (reply.gone) { words.push(t('{n} were not given back by the machines said to hold them: those copies no longer count, and are made again.').replace('{n}', reply.gone)); }
    if (reply.names && reply.names.length) { words.push(reply.names.join(', ')); }
    line.textContent = words.join(' ');
    line.title = new Date(reply.at * 1000).toLocaleString();
  }

  // What each other machine of the account shows, asked once a day.
  function showCompared(rows) {
    const line = $('st-compared');
    const wrong = rows.filter(function (one) { return one.confirmed; });
    const same = rows.filter(function (one) { return !one.files; });
    const words = wrong.map(function (one) {
      return (one.more ? t('At least {n} files are not the same here and on {machine}: {names}.')
        : t('{n} files are not the same here and on {machine}: {names}.'))
        .replace('{n}', one.files).replace('{machine}', one.machine).replace('{names}', one.names.join(', '));
    });
    if (same.length) {
      const oldest = Math.min.apply(null, same.map(function (one) { return one.at; }));
      words.push(t('Compared {when}: the same files as on {machines}.').replace('{when}', ago(oldest))
        .replace('{machines}', same.map(function (one) { return one.machine; }).join(', ')));
    }
    line.textContent = words.join(' ');
    line.hidden = !words.length;
    line.classList.toggle('error', wrong.length > 0);
  }

  // Copies of your files: what the choice on screen takes elsewhere, against
  // what the account's machines offer and are given.
  let balanceOf = null;
  let filesReached = [];
  function showBalance() {
    const line = $('st-copies-balance');
    const offer = $('st-copies-offer');
    offer.hidden = true;
    line.textContent = '';
    if (!balanceOf || !balanceOf.ownUsed) { return; }
    // Two copies, and one more for each part of the world two do not reach.
    const more = { 2: 1, 3: 2 }[$('st-copies-where').value] || 0;
    const least = balanceOf.ownUsed * 2;
    const most = balanceOf.ownUsed * (2 + more);
    const has = balanceOf.accountPledged + balanceOf.roomGiven;
    const words = [(more ? t('Your {size} take {least} to {most} on other machines.') : t('Your {size} take {least} on other machines.'))
      .replace('{size}', gigabytes(balanceOf.ownUsed)).replace('{least}', gigabytes(least)).replace('{most}', gigabytes(most)),
    t('Your machines offer {offered}.').replace('{offered}', gigabytes(balanceOf.accountPledged))];
    if (balanceOf.roomGiven) { words.push(t('Others give you {given}.').replace('{given}', gigabytes(balanceOf.roomGiven))); }
    if (most > has) {
      words.push(t('To give back as much as you take, offer {missing} more.').replace('{missing}', gigabytes(most - has)));
      offer.hidden = false;
    } else {
      words.push(t('You give at least as much as you take.'));
    }
    line.textContent = words.join(' ');
  }
  function offerMore() {
    const group = $('st-g-contribute');
    group.open = true;
    group.scrollIntoView();
    group.querySelector('summary').focus();
  }
  // How much of the account, not only how many machines, meets the level.
  function filesMet(asked) {
    const known = filesReached.filter(function (one) { return one !== null; });
    if (!known.length || isNaN(asked)) { return ''; }
    const met = known.filter(function (one) { return one >= asked; }).length;
    return t('About {percent} of your files have a copy at this level or above.')
      .replace('{percent}', Math.floor(met * 100 / filesReached.length) + ' %');
  }
