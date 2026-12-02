/** An error that maps directly to an HTTP response. */
export class HttpException extends Error {
  constructor(
    public readonly status: number,
    public readonly response: string | Record<string, unknown> = defaultMessage(status),
  ) {
    super(typeof response === 'string' ? response : String((response as any).message ?? defaultMessage(status)));
    this.name = new.target.name;
  }

  toBody(): Record<string, unknown> {
    if (typeof this.response === 'string') {
      return { statusCode: this.status, message: this.response, error: defaultMessage(this.status) };
    }
    return { statusCode: this.status, ...this.response };
  }
}

const MESSAGES: Record<number, string> = {
  400: 'Bad Request',
  401: 'Unauthorized',
  403: 'Forbidden',
  404: 'Not Found',
  405: 'Method Not Allowed',
  409: 'Conflict',
  413: 'Payload Too Large',
  415: 'Unsupported Media Type',
  422: 'Unprocessable Entity',
  500: 'Internal Server Error',
};

function defaultMessage(status: number): string {
  return MESSAGES[status] ?? 'Error';
}

export class BadRequestException extends HttpException {
  constructor(response?: string | Record<string, unknown>) { super(400, response ?? 'Bad Request'); }
}
export class UnauthorizedException extends HttpException {
  constructor(response?: string | Record<string, unknown>) { super(401, response ?? 'Unauthorized'); }
}
export class ForbiddenException extends HttpException {
  constructor(response?: string | Record<string, unknown>) { super(403, response ?? 'Forbidden'); }
}
export class NotFoundException extends HttpException {
  constructor(response?: string | Record<string, unknown>) { super(404, response ?? 'Not Found'); }
}
export class ConflictException extends HttpException {
  constructor(response?: string | Record<string, unknown>) { super(409, response ?? 'Conflict'); }
}
