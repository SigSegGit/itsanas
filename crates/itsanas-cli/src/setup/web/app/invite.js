  // Inviting somebody with room, and being invited (/api/invite, /api/invited).
  // What an invitation says is shown and nothing is done with it before a yes:
  // its text comes from a message, or from a link another app opened.

  function whenIs(seconds) { return new Date(seconds * 1000).toLocaleDateString(document.documentElement.lang); }

  // What was read, in a person's words; `ok` when it can be used.
  function invitationSaid(seen) {
    const named = function (text) { return text.replaceAll('{name}', function () { return seen.name; }); };
    if (seen.state === 'unread') { return { ok: false, text: t(seen.why) }; }
    if (seen.state === 'own') { return { ok: false, text: t('This is an invitation of your own account: send it to somebody else.') }; }
    if (seen.state === 'late') { return { ok: false, text: t('This invitation is over: ask for another.') }; }
    if (seen.state === 'elsewhere') {
      return { ok: false, text: t('This invitation is for another network than yours, {where}. Nothing was changed.').replace('{where}', function () { return seen.coordinator; }) };
    }
    if (seen.state === 'stranger') { return { ok: false, text: t('The network does not know who made this invitation: do not use it. Nothing was changed.') }; }
    if (seen.state !== 'ok' && seen.state !== 'unasked') { return { ok: false, text: t('The network of this invitation cannot be asked who made it. Try again in a moment.') }; }
    let text = seen.bytes
      ? named(t('{name} invites you, and gives you {size} on their machines for your copies.')).replace('{size}', gigabytes(seen.bytes))
      : named(t('{name} invites you.'));
    if (!seen.official) {
      text += ' ' + named(t('Their network is {where}, not the usual one: go on only if you know {name}.')).replace('{where}', function () { return seen.coordinator; });
    }
    if (seen.state === 'unasked') { text += ' ' + t('It is asked who made this invitation once you say yes.'); }
    return { ok: true, text: text };
  }

  // Read the text of `field`: what it says is on `line`, and `yes` shows when
  // it can be used. The answer to a text changed since is not shown.
  async function readInvitation(field, line, yes) {
    const text = field.value.trim();
    yes.hidden = true;
    if (!text) { line.textContent = ''; return null; }
    const done = busy(line);
    let seen;
    try { seen = await api('POST', '/api/invited', { text: text }); } catch (e) { done(); line.textContent = e.message; return null; }
    done();
    if (field.value.trim() !== text) { return null; }
    const told = invitationSaid(seen);
    line.textContent = told.text;
    yes.hidden = !told.ok;
    return told.ok ? { text: text, seen: seen, told: told.text } : null;
  }

  // The link this app was opened with is answered: not offered again.
  function invitationAnswered() {
    api('POST', '/api/host', { name: 'invitation' }).catch(function () { /* offered again next time */ });
  }

  // A link opened while the page was behind another app: `offer` it once.
  function watchInvitations(field, offer) {
    document.addEventListener('visibilitychange', async function () {
      if (document.hidden) { return; }
      let link;
      try { link = (await api('GET', '/api/state')).host.invitation; } catch (e) { return; }
      if (link && link !== field.value) { offer(link); }
    });
  }

  // ---- setup: "I was invited"

  // The invitation said yes to, whose network is then the one asked.
  let invited = null;

  function showInvited() {
    const on = Boolean(invited);
    $('account-kind').hidden = on;
    $('account-lead').hidden = on;
    $('invite-row').hidden = on;
    $('coordinator-row').hidden = on;
    $('account-invited').hidden = !on;
    $('account-invited').textContent = on ? invited.told : '';
    if (on) { $('join-only').hidden = true; }
  }

  function initInvited(state) {
    let read = null;
    const field = $('invited-text');
    const forget = function () { read = null; $('invited-yes').hidden = true; $('invited-said').textContent = ''; };
    const look = async function () { read = await readInvitation(field, $('invited-said'), $('invited-yes')); };
    field.addEventListener('input', function () { forget(); if (invited) { invited = null; showInvited(); } });
    $('invited-look').addEventListener('click', look);
    $('invited-go').addEventListener('click', function () {
      if (!read) { return; }
      invited = read;
      showInvited();
      nameChanged();
      go('account');
    });
    $('invited-no').addEventListener('click', function () {
      field.value = '';
      forget();
      invited = null;
      showInvited();
      invitationAnswered();
    });
    const offer = function (link) {
      field.value = link;
      forget();
      invited = null;
      showInvited();
      $('invited').open = true;
      look();
    };
    if (state.host.invitation) { offer(state.host.invitation); }
    // Not over a setup that runs, nor one whose account is made.
    watchInvitations(field, function (link) {
      if (done.account || !$('run-panel').hidden) { return; }
      offer(link);
      go('welcome');
    });
  }

  // ---- Settings: "Invite somebody"

  // The message, in the language of the page: what it is, where to get it, the link.
  function invitationMessage(made) {
    return [
      t('{name} invites you to ITSaNAS, with {size} of room on their machines for copies of your files. Only you can read them.')
        .replace('{name}', function () { return made.name; }).replace('{size}', gigabytes(made.bytes)),
      '',
      t('Install it on Windows or Android from:') + ' ' + made.install,
      t('On a Mac or Linux, in a terminal:') + ' ' + made.command,
      '',
      t('Then open this link on your phone, or choose "I was invited" and paste this whole message. It works until {when}.').replace('{when}', whenIs(made.until)),
      '',
      made.link,
    ].join('\n');
  }

  const INVITATION_STATES = {
    waiting: N('waiting, until {when}'),
    joined: N('joined as {name}'),
    back: N('ended'),
    late: N('nobody used it in time'),
  };

  function showInvitations(reply) {
    $('st-invite-given').textContent = t('Your machines offer {all}. Given to others on each: {given}. Waiting in invitations: {promised}.')
      .replace('{all}', gigabytes(reply.offered)).replace('{given}', gigabytes(reply.given)).replace('{promised}', gigabytes(reply.promised));
    const list = $('st-invite-list');
    list.textContent = '';
    reply.invitations.forEach(function (one) {
      const words = [gigabytes(one.bytes),
        t(INVITATION_STATES[one.state]).replace('{when}', whenIs(one.until)).replace('{name}', function () { return one.name; })];
      if (one.word) { words.unshift(one.word); }
      if (one.others.length) { words.push(t('also tried by {names}: they have nothing').replace('{names}', function () { return one.others.join(', '); })); }
      const item = holdingLine(words);
      if (one.state === 'waiting' || one.state === 'joined') {
        const joined = one.state === 'joined';
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = t(joined ? N('Give no more') : N('Take back'));
        button.onclick = function () {
          if (joined && !confirm(t('Give no more room to {name}?').replace('{name}', function () { return one.name; }))) { return; }
          invitations({ action: 'back', id: one.id }, joined
            ? t('Given no more. What your machines already hold for them stays.')
            : t('Taken back: it gives no room any more.'));
        };
        item.appendChild(document.createTextNode(' '));
        item.appendChild(button);
      }
      list.appendChild(item);
    });
    if (!reply.invitations.length) { list.appendChild(holdingLine([t('None yet.')])); }
    const showing = $('st-invited-list');
    showing.textContent = '';
    reply.showing.forEach(function (one) {
      showing.appendChild(holdingLine([one.name, gigabytes(one.bytes), t(one.older
        ? N('waiting: their machine runs an older ITSaNAS')
        : N('waiting: one of their machines must be on and answer'))]));
    });
  }

  function showInvitation(made) {
    $('st-invite-made').hidden = !made;
    if (!made) { return; }
    const code = $('st-invite-qr');
    code.replaceChildren();
    if (made.qr) { code.appendChild(document.importNode(new DOMParser().parseFromString(made.qr, 'image/svg+xml').documentElement, true)); }
    $('st-invite-text').textContent = invitationMessage(made);
  }

  async function invitations(form, said) {
    const line = $('st-invite-said');
    const done = busy(line);
    let reply;
    try { reply = await api(form ? 'POST' : 'GET', '/api/invite', form); } catch (e) { done(); line.textContent = e.message; return null; }
    done();
    showInvitations(reply);
    if (form) { showInvitation(reply.made); }
    if (said) { line.textContent = said; }
    return reply;
  }

  function invite() {
    invitations({ action: 'new', gb: $('st-invite-gb').value, word: $('st-invite-word').value, days: $('st-invite-days').value },
      t('Ready to send.'));
  }

  async function copyInvitation() {
    const box = $('st-invite-text');
    try { await navigator.clipboard.writeText(box.textContent); } catch (e) { getSelection().selectAllChildren(box); document.execCommand('copy'); }
    $('st-invite-said').textContent = t('Copied: paste it in a message to one person.');
  }

  function initInvite(state) {
    let read = null;
    const field = $('st-invited-text');
    const line = $('st-invited-said');
    const look = async function () { read = await readInvitation(field, line, $('st-invited-yes')); };
    const forget = function () { read = null; field.value = ''; $('st-invited-yes').hidden = true; invitationAnswered(); };
    $('st-g-invite').addEventListener('toggle', function () { if ($('st-g-invite').open) { invitations(); } });
    $('st-invite-go').addEventListener('click', invite);
    $('st-invite-copy').addEventListener('click', copyInvitation);
    $('st-invite-share').addEventListener('click', function () {
      api('POST', '/api/host', { name: 'share', value: $('st-invite-text').textContent }).catch(function (e) { $('st-invite-said').textContent = e.message; });
    });
    field.addEventListener('input', function () { read = null; $('st-invited-yes').hidden = true; line.textContent = ''; });
    $('st-invited-look').addEventListener('click', look);
    $('st-invited-no').addEventListener('click', function () { forget(); line.textContent = ''; });
    $('st-invited-go').addEventListener('click', async function () {
      if (!read) { return; }
      const name = read.seen.name;
      let reply;
      try { reply = await api('POST', '/api/invite', { action: 'accept', text: read.text }); } catch (e) { line.textContent = e.message; return; }
      forget();
      showInvitations(reply);
      line.textContent = t('Done. Your copies go to the machines of {name} once one of them answered.').replace('{name}', function () { return name; });
    });
    const offer = function (link) {
      field.value = link;
      read = null;
      $('st-g-invite').open = true;
      look();
      $('st-invited-card').scrollIntoView();
    };
    if (state.host.invitation) { offer(state.host.invitation); }
    watchInvitations(field, offer);
  }

