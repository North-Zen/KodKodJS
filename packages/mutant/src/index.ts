import './core/metadata.ts'; // installs Reflect.metadata before any decorated class is defined

export { MutantFactory } from './factory.ts';
export { Application, type ApplicationOptions, type Middleware } from './http/application.ts';
export { Router } from './http/router.ts';
export { Container, ModuleRef } from './core/container.ts';
export { defineMetadata, getMetadata, getOwnMetadata } from './core/metadata.ts';
export {
  Injectable, Module, Controller, Get, Post, Put, Patch, Delete,
  Body, Query, Param, Headers, Req, Res, Inject, UseGuards, HttpCode,
  type ExecutionContext, type Guard, type GuardRef, type Provider, type ModuleMetadata, type Token,
} from './common/decorators.ts';
export {
  HttpException, BadRequestException, UnauthorizedException, ForbiddenException,
  NotFoundException, ConflictException,
} from './common/errors.ts';
