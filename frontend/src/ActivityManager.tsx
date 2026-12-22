import { faBroom, faClockRotateLeft, faList, faThumbtack } from '@fortawesome/free-solid-svg-icons';
import AdminContentContainer from '@/elements/containers/AdminContentContainer.tsx';
import SubNavigation from '@/elements/navigation/SubNavigation.tsx';
import EntriesTab from './EntriesTab.tsx';
import HistoryTab from './HistoryTab.tsx';
import PinsTab from './PinsTab.tsx';
import RulesTab from './RulesTab.tsx';

const tabs = [
  { name: 'Entries', icon: faList, path: '/', element: <EntriesTab /> },
  { name: 'History', icon: faClockRotateLeft, path: '/history', element: <HistoryTab /> },
  { name: 'Pins', icon: faThumbtack, path: '/pins', element: <PinsTab /> },
  { name: 'Cleanup rules', icon: faBroom, path: '/rules', element: <RulesTab /> },
];

export default function ActivityManager() {
  return (
    <AdminContentContainer title='Activity Manager'>
      <SubNavigation baseUrl='/admin/activity-manager' items={tabs} />
    </AdminContentContainer>
  );
}
