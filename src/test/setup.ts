import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { afterEach } from 'vitest';
import { installFakeIntersectionObserver } from './intersection';

// A cold first render under parallel-agent load can outlast the 1s default before the first list appears.
configure({ asyncUtilTimeout: 4000 });
installFakeIntersectionObserver();

afterEach(cleanup);
