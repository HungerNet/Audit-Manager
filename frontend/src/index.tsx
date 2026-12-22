import { faUserShield } from '@fortawesome/free-solid-svg-icons';
import { Extension, type ExtensionContext } from 'shared';
import ActivityManager from './ActivityManager.tsx';

class ActivityManagerExtension extends Extension {
  public initialize(ctx: ExtensionContext): void {
    ctx.extensionRegistry.routes.addAdminRoute({
      name: 'Activity Manager',
      icon: faUserShield,
      path: '/activity-manager/*',
      element: ActivityManager,
      // Superusers pass every permission check, and no role can hold this one because it is not registered.
      // It only hides the page. The backend decides who may use it.
      permission: ['activity-manager.superuser'],
      category: 'access',
    });
  }
}

export default new ActivityManagerExtension();
