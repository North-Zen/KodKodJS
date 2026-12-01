const u = new URL('https://example.com:8443/a/b?x=1&y=two#frag');
console.log(u.protocol);
console.log(u.hostname);
console.log(u.port);
console.log(u.pathname);
console.log(u.searchParams.get('y'));
u.searchParams.set('z', '3');
console.log(u.toString());
