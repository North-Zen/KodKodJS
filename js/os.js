// Built-in node:os implementation for KodKodJS

const os = {
  cpus() {
    const cpuCount = typeof __kod_os_cpus === 'function' ? Number(__kod_os_cpus()) : 1;
    const list = [];
    for (let i = 0; i < cpuCount; i++) {
      list.push({
        model: 'CPU Core',
        speed: 2400,
        times: { user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }
      });
    }
    return list;
  },

  totalmem() {
    const mem = typeof __kod_os_memory === 'function' ? JSON.parse(__kod_os_memory()) : { total: 0 };
    return Number(mem.total) || 0;
  },

  freemem() {
    const mem = typeof __kod_os_memory === 'function' ? JSON.parse(__kod_os_memory()) : { free: 0 };
    return Number(mem.free) || 0;
  },

  homedir() {
    return typeof __kod_os_homedir === 'function' ? __kod_os_homedir() : '/';
  },

  tmpdir() {
    return (typeof process !== 'undefined' && process.env && (process.env.TMPDIR || process.env.TMP || process.env.TEMP)) || '/tmp';
  },

  hostname() {
    return typeof __kod_os_hostname === 'function' ? __kod_os_hostname() : 'localhost';
  },

  platform() {
    return typeof process !== 'undefined' ? process.platform : 'linux';
  },

  arch() {
    return typeof process !== 'undefined' ? process.arch : 'x64';
  },

  type() {
    const p = os.platform();
    if (p === 'linux') return 'Linux';
    if (p === 'darwin') return 'Darwin';
    if (p === 'win32') return 'Windows_NT';
    return p;
  },

  release() {
    return '1.0.0';
  },

  EOL: typeof process !== 'undefined' && process.platform === 'win32' ? '\r\n' : '\n'
};

module.exports = os;
module.exports.default = os;
