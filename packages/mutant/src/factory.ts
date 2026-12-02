import { Application, type ApplicationOptions } from './http/application.ts';

export const MutantFactory = {
  /** Build the dependency graph and routes for `rootModule`. Call `app.listen(port)` to serve. */
  create(rootModule: Function, options?: ApplicationOptions): Application {
    return new Application(rootModule, options);
  },
};
